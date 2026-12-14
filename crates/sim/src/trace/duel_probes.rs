//! The duel mode's probes (`kjk sim probes --only "duel rules"`): duels of
//! the `m6` trace's made-up fighters (`duels::play`) under the Advanced
//! rules, each check saying the numbers it saw. A perfect block refills its
//! blocker and staggers its attacker, and disarms it only when the cost
//! leaves it with no Stamina; a held block drains the Stamina; a blocked
//! swing costs its attacker the swing and the block; the attacker's own
//! Stamina picks the bounce it plays; a blocker worn down has its guard
//! broken and is set back up; the same fight decides the same way under
//! every seed; the Stamina refills, not while block is held; a creature
//! blocks of itself; a player turns bolts only holding block, a vibroblade
//! parries blows but turns no bolt; a blade put away is drawn by a held
//! block; the companion the player leads blocks only by the block button; a
//! kick floors one not absorbing it; a creature's worn staff breaks, a
//! player's never wears; a block held while running holds at the run's own
//! speed; two swings meeting lock; and under JA the block key changes
//! nothing, and the kick key changes nothing for a fighter without a staff.
//! Under both rule sets the kick key, the alternate attack and attack with
//! the alternate attack start the moves `KEY_MOVES` lists.

use super::duels::play;
use crate::Seat;
use crate::combat::Fighter;
use crate::combat::fighter::Outcome;
use crate::combat::saber::Move;
use crate::combat::saber::duel::exchange::{Guard, Took};
use crate::combat::saber::duel::shots;
use crate::combat::saber::duel::tap::{self, Tapped};
use crate::combat::saber::duel::{DuelWire as _, Pace};
use crate::combat::sheet::feats;
use crate::probe::{Checks, check};
use crate::snapshot::{Kind, Snapshot};

/// Two medium-style players 45 units apart facing each other, lit, under
/// `rules`, with `more` directives before they begin and `then` after.
fn duel(rules: &str, more: &str, then: &str) -> String {
    duel_of(rules, ["medium", "medium"], more, then)
}

/// `duel` with each seat's fighter kind (`strong`, `staff`, ...).
fn duel_of(rules: &str, [one, two]: [&str; 2], more: &str, then: &str) -> String {
    format!(
        "scenario probe\nrules {rules}\nseed 7\n\
         fighter 0 {one} x=0 defence=2 tiers=2 fp=100 hp=400\n\
         fighter 1 {two} x=45 yaw=180 defence=2 tiers=2 fp=100 hp=400\n\
         {more}\nbegin\ntick 1 b0=attack b1=attack\ntick 60\n{then}\n"
    )
}

/// `line` repeated `times` times, a line each.
fn times(line: &str, times: usize) -> String {
    vec![line; times].join("\n")
}

/// A seat's fighter in `snapshot`.
fn seat(snapshot: &Snapshot, n: u8) -> Option<Fighter> {
    snapshot.own(Seat(n)).and_then(|entity| entity.fighter)
}

/// The first placed creature's fighter in `snapshot`.
fn creature(snapshot: &Snapshot) -> Option<Fighter> {
    snapshot.entities.iter().find_map(|entity| {
        (entity.kind == Kind::Object(crate::module::ObjectKind::Creature, 0))
            .then_some(entity.fighter)
            .flatten()
    })
}

/// Seat `n`'s fighter every tick of `ticks`.
pub(super) fn fighters(ticks: &[Snapshot], n: u8) -> Vec<Fighter> {
    ticks.iter().filter_map(|tick| seat(tick, n)).collect()
}

/// A fighter's meter: its block points.
fn meter(f: &Fighter) -> i32 {
    i32::from(f.saber.duel.points)
}

/// What a blocker's bar fell by over a fight, in all: every fall from one
/// tick to the next added up. A player holding block never refills, so the
/// bar only falls, except where an empty block sets it back up.
fn paid(ticks: &[Fighter]) -> i32 {
    ticks
        .windows(2)
        .map(|pair| (meter(&pair[0]) - meter(&pair[1])).max(0))
        .sum()
}

/// Every row of a rule's own table checked: what `played` gives for each
/// input against what the rules ask. Each row is said, whether it held or
/// not.
fn rule_rows<I: std::fmt::Debug + Copy, V: PartialEq + std::fmt::Debug>(
    rows: &[(I, V)],
    played: impl Fn(I) -> V,
) -> (bool, String) {
    let mut right = true;
    let mut said = Vec::new();
    for (input, want) in rows {
        let got = played(*input);
        right &= got == *want;
        said.push(format!("{input:?} gives {got:?}, the rules ask {want:?}"));
    }
    (right, said.join("; "))
}

/// How many of `f`'s events recorded `outcome`.
pub(super) fn count_events(ticks: &[Fighter], outcome: Outcome) -> usize {
    let mut seen = std::collections::BTreeSet::new();
    for f in ticks {
        for event in f.events.iter().flatten() {
            if event.result == outcome {
                seen.insert(event.sequence);
            }
        }
    }
    seen.len()
}

/// The ticks the duel's lighting and settling take (`duel`): what is
/// kept before `then` begins.
const SETTLED: usize = 61;

/// What one exchange decided, as the blades' tap told it
/// (`duel::tap::Tapped::Exchange`).
#[derive(Debug, Clone, Copy)]
struct Met {
    /// The Stamina each side held as the decision read it, the attacker
    /// first.
    points: [i32; 2],
    /// What each side played, the attacker first.
    took: [Took; 2],
    stopped: bool,
    perfect: bool,
    /// How the blocker was guarding.
    guard: Guard,
    /// The blocker's Stamina could not pay for the block.
    emptied: bool,
}

/// `text` played, with every exchange its blades decided.
fn played(text: &str) -> Result<(Vec<Snapshot>, Vec<Met>), String> {
    tap::listen();
    let ticks = play(text);
    let met = tap::take()
        .into_iter()
        .filter_map(|tapped| match tapped {
            Tapped::Exchange {
                points,
                took,
                perfect,
                stopped,
                guard,
                emptied,
                ..
            } => Some(Met {
                points,
                took,
                stopped,
                perfect,
                guard,
                emptied,
            }),
            Tapped::Block { .. } | Tapped::Clash { .. } => None,
        })
        .collect();
    tap::stop();
    Ok((ticks?, met))
}

/// The first blow seat 1's held block stopped plainly (no perfect block).
fn first_blocked(met: &[Met]) -> Option<Met> {
    met.iter()
        .find(|met| met.stopped && !met.perfect && met.guard == Guard::Held)
        .copied()
}

/// Every row of `bands` checked: what the fight of a side set to `points`
/// Stamina played, against what the rules ask. Each row's numbers are
/// said, whether it held or not.
fn band_rows(
    bands: &[(i32, Took)],
    played: impl Fn(i32) -> Result<Took, String>,
) -> Result<(bool, String), String> {
    let mut right = true;
    let mut said = Vec::new();
    for &(points, want) in bands {
        let took = played(points)?;
        right &= took == want;
        said.push(format!(
            "from {points} Stamina it played {took:?}, the rules ask {want:?}"
        ));
    }
    Ok((right, said.join("; ")))
}

/// A fight where seat 1 blocks perfectly: block held with attack pressed
/// afresh more often than the window lasts, so a window is open when seat
/// 0's swing lands. Seat 0 starts with `points` Stamina, and the blocker's
/// own is at half so its reward shows.
fn perfect_fight(points: i32) -> String {
    let set = if points > 0 {
        format!("duel 0 points={points}\n")
    } else {
        String::new()
    };
    let spells = format!(
        "{set}duel 1 points=50\nstat 1 fp 5000\n{}\n",
        times(
            "tick 15 b0=attack h1=block b1=attack\ntick 1 b0=attack h1=block",
            40
        )
    );
    // The blocker is level 20, so its Stamina holds 100 and it never
    // runs empty before the first perfect block. An empty block would
    // stagger it, and a landed blow gives the attacker Stamina back
    // (`gains::HURT`), which is what the attacker's own Stamina is read for
    // here.
    duel("advanced", "sheet 1 level=20", &spells)
}

/// A perfect block: the blocker's Stamina and the attacker's around it,
/// what the attacker plays, and the blocker's riposte window.
fn perfect() -> Result<String, String> {
    let ticks = play(&perfect_fight(0))?;
    let (blocker, attacker) = (fighters(&ticks, 1), fighters(&ticks, 0));
    let at = (1..blocker.len())
        .find(|&i| blocker[i].saber.duel.perfect_at != blocker[i - 1].saber.duel.perfect_at)
        .ok_or("no perfect block in 640 ticks")?;
    let (before, after) = (meter(&blocker[at - 1]), meter(&blocker[at]));
    let (paid_from, paid_to) = (meter(&attacker[at - 1]), meter(&attacker[at]));
    // The blocker's riposte window (`Duel::riposte_until`).
    let riposte = blocker[at].saber.duel.riposte_until > blocker[at - 1].saber.duel.riposte_until;
    let reeling = attacker[at..(at + 3).min(attacker.len())]
        .iter()
        .find(|f| f.saber.current_move.broken() || f.saber.current_move.bounce())
        .map(|f| f.saber.current_move);
    check(
        after > before && paid_to < paid_from && reeling.is_some() && riposte,
        format!(
            "advanced: perfect block at tick {at}: the blocker's Stamina {before} -> {after}, \
             the attacker's {paid_from} -> {paid_to}, it plays {}, riposte {riposte}",
            reeling.map_or("nothing", Move::name)
        ),
    )
}

/// What a perfectly blocked attacker who began with `points` Stamina
/// plays, and the Stamina it truly held when the perfect block met it.
fn perfect_took(points: i32) -> Result<(Took, i32), String> {
    let (_, met) = played(&perfect_fight(points))?;
    met.iter()
        .find(|met| met.perfect)
        .map(|met| (met.took[0], met.points[0]))
        .ok_or_else(|| format!("no perfect block in 640 ticks from {points} Stamina"))
}

/// A perfect block disarms its attacker only when the cost
/// (`perfect::ATTACKER_COST`) leaves the attacker with no Stamina.
/// Otherwise it heavily staggers them. The Stamina the attacker truly held
/// when the block met it decides which, and is said for each row.
fn perfect_disarms_only_at_zero() -> Result<String, String> {
    use rules::duel::perfect;
    let mut right = true;
    let mut played = Vec::new();
    let mut said = Vec::new();
    for points in [100, 1] {
        let (took, left) = perfect_took(points)?;
        let want = if left - perfect::ATTACKER_COST <= 0 {
            Took::Disarm
        } else {
            Took::HeavyStagger
        };
        right &= took == want;
        played.push(took);
        said.push(format!(
            "an attacker that began with {points} Stamina held {left} when the block met it and \
             played {took:?}, the rules ask {want:?}"
        ));
    }
    // One row must be disarmed and the other staggered, or the rule is
    // never tried.
    let both = played.contains(&Took::Disarm) && played.contains(&Took::HeavyStagger);
    check(
        right && both,
        format!("advanced: a perfect block, {}", said.join("; ")),
    )
}

/// One swing stopped by a held block: its attacker pays for starting the
/// swing (`costs::SWING`) and for the block (`block::BLOCKED`), and for
/// nothing else.
fn blocked_swing_costs_attacker() -> Result<String, String> {
    use crate::combat::saber::duel::standing;
    use rules::duel::{block, costs};
    let ticks = play(&duel("advanced", "", "tick 600 b0=attack h1=block"))?;
    let points: Vec<i32> = fighters(&ticks, 0).iter().map(meter).collect();
    // A seat's made-up fighter is level 1, so its Stamina is full at 62.
    let full = i32::from(standing::cap(1));
    let swung = full - costs::SWING;
    let at = points
        .iter()
        .position(|&left| left < swung)
        .ok_or_else(|| {
            format!("the attacker never paid for a blocked swing: it kept {swung} Stamina at worst")
        })?;
    let (lost, want) = (full - points[at], costs::SWING + block::BLOCKED);
    check(
        lost == want && points[..at].contains(&swung),
        format!(
            "advanced: the attacker's Stamina fell {full} -> {swung} on starting the swing and \
             -> {} once it was blocked, {lost} lost in all; the rules ask {want}",
            points[at]
        ),
    )
}

/// A creature swinging into a player's held block: the creature pays for
/// every blocked swing and is given nothing back, so it ends the fight with
/// less Stamina than it began with. No exchange rewards an attacker whose
/// blow was stopped.
fn npc_pays_for_a_blocked_swing() -> Result<String, String> {
    let text = "scenario probe\nrules advanced\nseed 7\n\
                fighter 0 medium x=0 defence=2 tiers=2 fp=100 hp=400\n\
                creature medium x=45 yaw=180 defence=2 tiers=2 fp=100 hp=400\n\
                begin\ntick 1 b0=attack\ntick 60\ntick 2000 h0=block c0=0\n";
    let (ticks, met) = played(text)?;
    let them: Vec<Fighter> = ticks.iter().filter_map(creature).collect();
    let (first, last) = (
        them.first().ok_or("no creature")?,
        them.last().ok_or("no creature")?,
    );
    let (before, after) = (meter(first), meter(last));
    let blocked = met.iter().filter(|met| met.stopped).count();
    check(
        blocked > 0 && after < before,
        format!(
            "advanced: the player's held block stopped {blocked} of the creature's swings; the \
             creature's Stamina went {before} -> {after}"
        ),
    )
}

/// What an attacker that held `points` Stamina before its swing plays when
/// a held block stops it.
fn blocked_bounce(points: i32) -> Result<Took, String> {
    let then = format!("duel 0 points={points}\ntick 600 b0=attack h1=block");
    let (_, met) = played(&duel("advanced", "", &then))?;
    first_blocked(&met)
        .map(|met| met.took[0])
        .ok_or_else(|| format!("no blow stopped by the held block from {points} Stamina"))
}

/// The attacker's own Stamina picks the bounce after a blocked swing
/// (`block::BOUNCE_BANDS`), read after the swing's cost and the block's.
fn tired_attacker_staggers() -> Result<String, String> {
    let bands = [
        (15, Took::HeavyStagger),
        (40, Took::Bounce(Pace::Blocked)),
        (100, Took::Bounce(Pace::Parried)),
    ];
    let (right, said) = band_rows(&bands, blocked_bounce)?;
    check(right, format!("advanced: a blocked swing, {said}"))
}

/// A blocker with less Stamina than the block costs: the blow is still
/// stopped, the blocker is staggered, knocked down or disarmed by it, and its
/// Stamina is set to `meters::BROKEN_TO`. A blocker above the tired mark never
/// pays more than it has, since no block costs more than a tenth of the bar.
fn empty_block_stops_the_blow() -> Result<String, String> {
    let broken_to = rules::duel::meters::BROKEN_TO;
    let then = "duel 1 points=3\ntick 600 b0=attack h1=block";
    let (ticks, met) = played(&duel("advanced", "", then))?;
    // Only an empty block leaves a held block's blow stopped and the blocker
    // reeling, down or disarmed with so little Stamina.
    let broke = met
        .iter()
        .position(|met| met.stopped && met.emptied && met.guard == Guard::Held);
    let points: Vec<i32> = fighters(&ticks, 1).iter().map(meter).collect();
    let lowest = points.iter().copied().min().unwrap_or(0);
    let back = points.iter().position(|&left| left == broken_to);
    check(
        broke.is_some() && back.is_some(),
        format!(
            "advanced: the blocker's empty block stopped the blow on exchange {}; its Stamina fell to {lowest} \
             and stood at {broken_to} on tick {}",
            broke.map_or("never".into(), |at| at.to_string()),
            back.map_or("never".into(), |at| at.to_string())
        ),
    )
}

/// The same fight under several seeds: the exchange reads no random number,
/// so the first blow a held block stops is answered the same way every
/// time.
fn same_fight_same_result() -> Result<String, String> {
    let mut seen = Vec::new();
    for seed in 1..=SAME_SEEDS {
        let more = format!("seed {seed}");
        let (_, met) = played(&duel("advanced", &more, "tick 600 b0=attack h1=block"))?;
        let first = first_blocked(&met)
            .ok_or_else(|| format!("no blow stopped by the held block on seed {seed}"))?;
        seen.push(first.took);
    }
    let same = seen.windows(2).all(|pair| pair[0] == pair[1]);
    check(
        same,
        format!("advanced: the first blocked swing of {SAME_SEEDS} seeds was answered {seen:?}"),
    )
}

/// The seeds `same_fight_same_result` tries.
const SAME_SEEDS: u64 = 5;

/// How many times a duel's encoding held before the one bar: the thirteen
/// it holds now and the time the mishap count next fell, which stood fifth.
const OLD_TIMES: u64 = 14;

/// A saber saved before the one bar, decoded at the snapshot version just
/// before the Advanced rules' gate: its Stamina is kept and it is not
/// tired, while the mishap count, the fatigued and drained marks and the
/// decay time are dropped. The times after the dropped one still land in
/// the right fields, which the refill's and the disarm guard's show.
fn old_duel_state_loads() -> Result<String, String> {
    use crate::combat::saber::duel::Duel;
    use crate::wire::{Reader, Versions, Writer};
    let mut out = Writer(Vec::new());
    out.u8(42);
    // The mishap count, dropped.
    out.u8(9);
    // The old flags: fatigued stood at bit 0 and drained at bit 4.
    out.u16(1 | 1 << 4);
    // Each time its own number of seconds, in the old order.
    for nth in 1..=OLD_TIMES {
        out.u64(nth * 1000);
    }
    // The pace, the hilt's wear and the perfect parry playing.
    out.u8(0);
    out.u16(3);
    out.u8(0);
    let bytes = out.0;
    let before = crate::since::snapshot::FEAT_ADVANCED_COMBAT.1 - 1;
    let versions = Versions {
        snapshot: before,
        ..Versions::THIS_BUILD
    };
    let mut read = Reader::new("duel", &bytes).with_versions(versions);
    let duel = Duel::decode(&mut read)
        .map_err(|error| format!("a saber saved before the one bar: {error}"))?;
    check(
        duel.points == 42
            && !duel.tired()
            && duel.wear == 3
            && duel.refill_at == 4000
            && duel.guard_until == 6000,
        format!(
            "a saber from snapshot version {before}: {} Stamina, tired {}, wear {}, the refill \
             at {} ms and the disarm guard until {} ms",
            duel.points,
            duel.tired(),
            duel.wear,
            duel.refill_at,
            duel.guard_until
        ),
    )
}

/// Starting a swing takes Stamina from a creature as it does from a player
/// (`costs::SWING`): three swings begun take three times the cost.
fn swing_charges_creatures() -> Result<String, String> {
    use crate::combat::saber::duel::meter;
    use rules::duel::{costs, meters};
    let swings = [Move::A_TL2BR, Move::A_BR2TL, Move::A_T2B];
    let mut f = Fighter::fresh(10_000, 10);
    f.saber.duel.points = meters::POINTS_MAX;
    let mut current = Move::READY;
    for next in swings {
        meter::started(&mut f, current, next, meters::POINTS_MAX);
        current = next;
    }
    let (lost, want) = (
        i32::from(meters::POINTS_MAX) - meter(&f),
        swings.len() as i32 * costs::SWING,
    );
    check(
        lost == want,
        format!(
            "a creature's {} swings took {lost} Stamina, the rules ask {want}",
            swings.len()
        ),
    )
}

/// The kick move starts read by the meter: the move before, the move begun,
/// and whether beginning it takes `kicks::USES` Stamina.
const KICK_STARTS: [(&str, Move, Move, bool); 6] = [
    ("kick_start_uses_stamina", Move::READY, Move::KICK_F, true),
    (
        "special_kick_start_uses_stamina",
        Move::READY,
        Move::KICK_S,
        true,
    ),
    (
        "air_kick_start_uses_stamina",
        Move::READY,
        Move::KICK_F_AIR,
        true,
    ),
    (
        "kick_after_a_swing_uses_stamina",
        Move::A_T2B,
        Move::KICK_R,
        true,
    ),
    (
        "hilt_bash_uses_no_stamina",
        Move::READY,
        Move::HILT_BASH,
        false,
    ),
    (
        "kick_into_kick_uses_stamina_once",
        Move::KICK_F,
        Move::KICK_F_AIR,
        false,
    ),
];

/// A fighter with full Stamina begins `next` after `current`. It must lose
/// `kicks::USES` Stamina when `uses` is set, and nothing otherwise.
fn kick_start(current: Move, next: Move, uses: bool) -> Result<String, String> {
    use crate::combat::saber::duel::meter;
    use rules::duel::{kicks, meters};
    let mut f = Fighter::fresh(10_000, 10);
    f.saber.duel.points = meters::POINTS_MAX;
    meter::started(&mut f, current, next, meters::POINTS_MAX);
    let lost = i32::from(meters::POINTS_MAX) - meter(&f);
    let want = if uses { kicks::USES } else { 0 };
    check(
        lost == want,
        format!(
            "{} after {} took {lost} Stamina, the rules ask {want}",
            next.name(),
            current.name()
        ),
    )
}

/// The Force pool no longer holds a block up: a player with no Force points
/// and 50 Stamina still blocks a swing and pays for it from the Stamina.
fn force_does_not_stop_a_block() -> Result<String, String> {
    let then = "duel 1 points=50\nstat 1 fp 0\ntick 600 b0=attack h1=block";
    let (ticks, met) = played(&duel("advanced", "", then))?;
    let blocker = fighters(&ticks, 1);
    let stopped = met.iter().filter(|met| met.stopped).count();
    let started = blocker
        .get(SETTLED)
        .map_or(0, |f| i32::from(f.saber.duel.points));
    let lowest = blocker.iter().map(meter).min().unwrap_or(0);
    check(
        stopped > 0 && lowest < started,
        format!(
            "advanced: a player with no Force points stopped {stopped} swings; its Stamina went \
             {started} -> {lowest}"
        ),
    )
}

/// A tired fighter's swings play slowly (`speed::TIRED` on top of the style's
/// speed), one above the tired mark at the style's own speed.
fn tired_swings_are_slow() -> Result<String, String> {
    use crate::combat::saber::duel::{Duel, play_speed};
    use rules::duel::{meters, speed};
    let at = |points: u8| {
        let duel = Duel {
            points,
            ..Duel::FRESH
        };
        play_speed(&duel, None, Move::A_TL2BR, 0)
    };
    let tired = meters::TIRED as u8;
    let (slow, normal) = (at(tired), at(tired + 1));
    let want = [speed::TIRED * speed::STYLES[1], speed::STYLES[1]];
    let marks = [
        Duel {
            points: tired,
            ..Duel::FRESH
        }
        .tired(),
        Duel {
            points: tired + 1,
            ..Duel::FRESH
        }
        .tired(),
    ];
    check(
        [slow, normal] == want && marks == [true, false],
        format!(
            "advanced: a swing from {tired} Stamina plays at {slow} normal speed and one from {} \
             at {normal}, the rules ask {want:?}; tired {marks:?}",
            tired + 1
        ),
    )
}

/// Block held alone against seat 0's swings: it pays from its block
/// points, the Force left alone.
fn held() -> Result<String, String> {
    let ticks = play(&duel("advanced", "", "tick 2000 b0=attack h1=block"))?;
    let blocker = fighters(&ticks, 1);
    let (first, last) = (
        blocker.first().ok_or("no ticks")?,
        blocker.last().ok_or("no ticks")?,
    );
    let blocks = count_events(&blocker, Outcome::Parried);
    let (points, force) = (
        (first.saber.duel.points, last.saber.duel.points),
        (first.fp, last.fp),
    );
    check(
        points.1 < points.0 && blocks > 0,
        format!(
            "advanced: {blocks} blows blocked; block points {} -> {}, Force (hundredths) {} -> {}",
            points.0, points.1, force.0, force.1
        ),
    )
}

/// The Stamina left standing: from 40 over ten seconds it refills; while
/// block is held it stays where it is.
fn refill() -> Result<String, String> {
    // The blocker settled, and at the end.
    let rest = |hold: &str| -> Result<[Fighter; 2], String> {
        let then = format!("duel 1 points=40\ntick 1250 {hold}");
        let blocker = fighters(&play(&duel("advanced", "", &then))?, 1);
        let first = *blocker.get(SETTLED).ok_or("no ticks")?;
        Ok([first, *blocker.last().ok_or("no ticks")?])
    };
    let (rested, holding) = (rest("")?, rest("h1=block")?);
    let points = rested.map(|f| f.saber.duel.points);
    let held = holding.map(|f| f.saber.duel.points);
    check(
        points[1] > points[0] && held[1] <= held[0],
        format!(
            "advanced: Stamina {} -> {} in 10 s; holding block, {} -> {}",
            points[0], points[1], held[0], held[1]
        ),
    )
}

/// A hostile creature with a saber, attacked by seat 0: it blocks of
/// itself, paying from its block points.
fn creature_blocks() -> Result<String, String> {
    let text = "scenario probe\nrules advanced\nseed 7\n\
                fighter 0 medium x=0 defence=2 tiers=2 fp=100 hp=400\n\
                creature medium x=45 yaw=180 defence=2 tiers=2 fp=100\n\
                begin\ntick 1 b0=attack\ntick 60\ntick 800 b0=attack c0=0\n";
    let ticks = play(text)?;
    let them: Vec<Fighter> = ticks.iter().filter_map(creature).collect();
    let (first, last) = (
        them.first().ok_or("no creature")?,
        them.last().ok_or("no creature")?,
    );
    let blocks = count_events(&them, Outcome::Parried);
    check(
        blocks > 0,
        format!(
            "advanced: the creature blocked {blocks} times; its Stamina {} -> {}",
            first.saber.duel.points, last.saber.duel.points
        ),
    )
}

/// Where a creature put at 200 on the floor's axis stands: the world keeps a
/// creature's place in its own frame, so the shooter is placed round what
/// the snapshot says.
fn creature_origin() -> Result<[f32; 2], String> {
    let z = 0.125 - crate::motion::SOLE_Z;
    let text = format!(
        "scenario probe\nrules advanced\nseed 7\nfighter 0 pistol x=0 hp=400\n\
         creature medium x=200 yaw=180 hp=400\nbegin\nput c0 200 0 {z} 180\ntick 1\n"
    );
    let ticks = play(&text)?;
    let origin = ticks
        .last()
        .and_then(|snapshot| {
            snapshot.entities.iter().find_map(|entity| {
                (entity.kind == Kind::Object(crate::module::ObjectKind::Creature, 0))
                    .then_some(entity.player)
                    .flatten()
            })
        })
        .map(|ps| ps.origin)
        .ok_or("no creature")?;
    Ok([origin[0], origin[1]])
}

/// What a pistol's bolts did to the target of `shot_from`: how many were
/// fired, how many the target deflected, how many hit it, the health it lost
/// and the Stamina it paid.
#[derive(Debug, Clone, Copy)]
pub(super) struct Shots {
    pub fired: usize,
    pub deflected: usize,
    pub hit: usize,
    pub lost: i32,
    pub paid: i32,
}

/// A pistol shooting the fighter `target` (a `fighter 1 KIND` or `creature
/// KIND` line), standing at 200 and facing 180 with `tier` tiers of Jedi
/// Defense, from `degrees` off the way it faces, the target holding `hold`,
/// under the Advanced rules: the bolts it deflected, the health it lost and
/// the Stamina it paid. The target has health enough to outlast every bolt,
/// and a second of quiet at the end lets the last bolt land.
fn shot_from(target: &str, tier: u8, hold: &str, degrees: f32) -> Result<Shots, String> {
    shot_in("advanced", target, tier, hold, degrees, "")
}

/// `shot_from` under the saber rules `rules`, the target put under the
/// `force` directive's keys `held` (for example `stunned=100000`) once its
/// lightsaber is lit and just before the shooting starts. No keys leave it
/// as `shot_from` has it.
pub(super) fn shot_in(
    rules: &str,
    target: &str,
    tier: u8,
    hold: &str,
    degrees: f32,
    held: &str,
) -> Result<Shots, String> {
    let creature_target = target.starts_with("creature");
    let held = if held.is_empty() {
        String::new()
    } else {
        let who = if creature_target { "c0" } else { "1" };
        format!("force {who} {held}")
    };
    // A creature turns to face its enemy unless its mind stands idle, so it
    // is kept flinching (a stunned creature would not defend itself) and the
    // shooter moves round it. A player always looks at the
    // shooter, so it is turned away from it by `degrees` instead.
    let (sin, cos) = (180.0 + degrees).to_radians().sin_cos();
    let (x, y) = if creature_target {
        let [x, y] = creature_origin()?;
        (x + 200.0 * cos, y + 200.0 * sin)
    } else {
        (0.0, 0.0)
    };
    let z = 0.125 - crate::motion::SOLE_Z;
    let (lights, sheet, still, keys) = if creature_target {
        let feats: Vec<String> = feats::JEDI_DEFENSE
            .iter()
            .take(usize::from(tier))
            .map(u16::to_string)
            .collect();
        (
            String::new(),
            if feats.is_empty() {
                String::new()
            } else {
                format!("sheet c0 feats={}", feats.join(","))
            },
            format!("put c0 200 0 {z} 180\nforce c0 pain=100000"),
            "c0=0".to_string(),
        )
    } else {
        (
            "b1=attack".to_string(),
            String::new(),
            String::new(),
            format!("t1={degrees}"),
        )
    };
    let text = format!(
        "scenario probe\nrules {rules}\nseed 7\n\
         fighter 0 pistol x={x:.3} y={y:.3} yaw={degrees} hp=400\n\
         {target} x=200 yaw=180 defence={tier} tiers=2 fp=100 hp=30000\n\
         {sheet}\nbegin\n{still}\ntick 1 {lights}\ntick 60\n{held}\n\
         tick 600 b0=attack {hold} {keys}\ntick 60 {hold} {keys}\n"
    );
    let ticks = play(&text)?;
    let them: Vec<Fighter> = if creature_target {
        ticks.iter().filter_map(creature).collect()
    } else {
        fighters(&ticks, 1)
    };
    let (first, last) = (them.first().ok_or("none")?, them.last().ok_or("none")?);
    // What deflecting paid (a bolt sent back that hurts its shooter
    // gives a little back).
    let points = |f: &Fighter| i32::from(f.saber.duel.points);
    let paid: i32 = them
        .windows(2)
        .map(|w| (points(&w[0]) - points(&w[1])).max(0))
        .sum();
    let fired: std::collections::BTreeSet<_> = ticks
        .iter()
        .flat_map(|snapshot| &snapshot.entities)
        .filter(|entity| entity.kind == Kind::Missile)
        .map(|entity| entity.id)
        .collect();
    let hit = [Outcome::Hit, Outcome::Critical, Outcome::Automatic]
        .into_iter()
        .map(|outcome| count_events(&them, outcome))
        .sum();
    Ok(Shots {
        fired: fired.len(),
        deflected: count_events(&them, Outcome::Deflected),
        hit,
        lost: first.hp - last.hp,
        paid,
    })
}

/// `shot_from` in front of a `kind` player holding `hold`, who has the first
/// two tiers of Jedi Defense.
fn shot_at(kind: &str, hold: &str) -> Result<(usize, i32, i32), String> {
    let shots = shot_from(&format!("fighter 1 {kind}"), 2, hold, 0.0)?;
    Ok((shots.deflected, shots.lost, shots.paid))
}

/// Who a bolt is shot at in `bolt_rows`.
#[derive(Debug, Clone, Copy)]
enum Target {
    /// A player with a lightsaber, holding block.
    Player,
    /// A player with a vibroblade, holding block.
    Vibroblade,
    /// A creature with a lightsaber.
    Creature,
}

/// What a bolt does in a row of `bolt_rows`.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Fate {
    /// Every bolt is deflected.
    Deflected,
    /// Every bolt lands on the target.
    Hit,
}

/// Every row of `(who, Jedi Defense tier, degrees off where they face, what
/// the rules ask)` played. A row holds only when every bolt fired is
/// accounted for as a deflection or a hit, so a bolt that vanishes fails it,
/// and every bolt does what the rules ask.
fn bolt_rows(rows: &[(Target, u8, i32, Fate)]) -> Result<(bool, String), String> {
    let mut right = true;
    let mut said = Vec::new();
    for &(who, tier, degrees, want) in rows {
        let (line, hold) = match who {
            Target::Player => ("fighter 1 medium", "h1=block"),
            Target::Vibroblade => ("fighter 1 vibroblade", "h1=block"),
            Target::Creature => ("creature medium", ""),
        };
        let shots = shot_from(line, tier, hold, degrees as f32)?;
        let Shots {
            fired,
            deflected,
            hit,
            ..
        } = shots;
        let did = match want {
            Fate::Deflected => deflected > 0,
            Fate::Hit => deflected == 0 && hit == fired,
        };
        right &= fired > 0 && fired == deflected + hit && did;
        said.push(format!(
            "{who:?} at tier {tier}, {degrees} degrees: of {fired} bolts {deflected} deflected \
             for {} Stamina and {hit} hit, {} health lost, the rules ask {want:?}",
            shots.paid, shots.lost
        ));
    }
    Ok((right, said.join("; ")))
}

/// Whether a shooter `degrees` off where a fighter faces lies in the arc of
/// Jedi Defense `tier`.
fn arc_at((tier, degrees): (u8, i32)) -> bool {
    let (sin, cos) = (degrees as f32).to_radians().sin_cos();
    shots::in_arc(tier, [1.0, 0.0, 0.0], [cos, sin, 0.0])
}

/// Each tier's arc, to either side: just inside, exactly on the edge and just
/// outside it; straight behind is outside every tier, and no feat covers
/// nothing.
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

/// What a deflected bolt of a normal cost costs a blocker, by feat tier and
/// weapon deflection bonus.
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

/// A bolt hitting a lit blade while not blocking turns wildly without draining
/// Stamina (`rules::duel::bolts::WILD` = `[0, 0]`).
fn wild_deflection_is_free() -> Result<String, String> {
    use crate::combat::missiles::Missile;
    use crate::combat::sheet::{Delivery, SaberShape, Sheet, Weapon};
    use crate::motion::MotionState;
    use crate::rng::SimRng;
    use crate::snapshot::SimId;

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
        let fate = crate::world::sabers::duel::bolt_block(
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

/// A lightsaber in hand without the Jedi Defense feat deflects nothing, even
/// with block held.
fn no_feat_no_deflection() -> Result<String, String> {
    let (right, said) = bolt_rows(&[(Target::Player, 0, 0, Fate::Hit)])?;
    check(right, format!("advanced: {said}"))
}

/// A vibroblade parries blows but never deflects a bolt, whatever the feat.
fn vibroblade_never_deflects() -> Result<String, String> {
    let (right, said) = bolt_rows(&[(Target::Vibroblade, 3, 0, Fate::Hit)])?;
    check(right, format!("advanced: {said}"))
}

/// A bolt from straight behind hits every tier, for a player and a creature.
/// A player with the third tier still deflects one from 100 degrees.
fn bolt_from_behind_hits() -> Result<String, String> {
    let mut rows = vec![(Target::Player, 3, 100, Fate::Deflected)];
    for who in [Target::Player, Target::Creature] {
        rows.extend((1..=3).map(|tier| (who, tier, 180, Fate::Hit)));
    }
    let (right, said) = bolt_rows(&rows)?;
    check(right, format!("advanced: {said}"))
}

/// A creature with the first tier is hit by a bolt from 80 degrees and
/// deflects one from 50, and the second tier deflects the one from 80.
fn creature_side_shot() -> Result<String, String> {
    let rows = [
        (Target::Creature, 1, -80, Fate::Hit),
        (Target::Creature, 1, 80, Fate::Hit),
        (Target::Creature, 1, 50, Fate::Deflected),
        (Target::Creature, 2, 80, Fate::Deflected),
    ];
    let (right, said) = bolt_rows(&rows)?;
    check(right, format!("advanced: {said}"))
}

/// A player with the first tier is hit by a bolt from 80 degrees and
/// deflects one from 50. A player with the second tier deflects one from 80
/// and is hit by one from 100.
fn player_side_shot() -> Result<String, String> {
    let rows = [
        (Target::Player, 1, 80, Fate::Hit),
        (Target::Player, 1, -50, Fate::Deflected),
        (Target::Player, 2, -80, Fate::Deflected),
        (Target::Player, 2, 100, Fate::Hit),
    ];
    let (right, said) = bolt_rows(&rows)?;
    check(right, format!("advanced: {said}"))
}

/// The way to a shooter that is not known is the way the bolt came from: a
/// bolt flying toward -x came from +x.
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
        crate::math::normalize(&mut way);
        way
    });
    check(right, format!("advanced: {said}"))
}

fn bolts() -> Result<String, String> {
    let (open, guarded) = (shot_at("medium", "")?, shot_at("medium", "h1=block")?);
    check(
        guarded.0 > open.0 && guarded.1 < open.1 && guarded.2 > 0,
        format!(
            "advanced: without block {} deflected, {} health lost; holding block {} deflected, {} \
             health lost, {} block points paid",
            open.0, open.1, guarded.0, guarded.1, guarded.2
        ),
    )
}

/// A player's vibroblade under MDA: held in block it parries a saber's
/// blows from its block points, as a lightsaber does; held against a
/// pistol it turns no bolt (only lightsabers do).
fn vibroblade_blocks() -> Result<String, String> {
    let then = "tick 2000 b0=attack h1=block";
    let blocker = fighters(
        &play(&duel_of("advanced", ["medium", "vibroblade"], "", then))?,
        1,
    );
    let parried = count_events(&blocker, Outcome::Parried);
    let points = (
        blocker.first().ok_or("no ticks")?.saber.duel.points,
        blocker.last().ok_or("no ticks")?.saber.duel.points,
    );
    let (deflected, lost, _) = shot_at("vibroblade", "h1=block")?;
    check(
        parried > 0 && points.1 < points.0 && deflected == 0 && lost > 0,
        format!(
            "advanced: the vibroblade parries {parried} blows, block points {} -> {}; \
             against bolts {deflected} deflected, {lost} health lost",
            points.0, points.1
        ),
    )
}

/// A player whose `kind` blade went away after a quiet spell holds block
/// against seat 0's swings: the block draws it, and it parries.
fn put_away_blocks(kind: &str) -> Result<String, String> {
    let then = "tick 1500\ntick 1500 b0=attack h1=block";
    let ticks = play(&duel_of("mda", ["medium", kind], "", then))?;
    let blocker = fighters(&ticks, 1);
    let away = blocker.get(1500).ok_or("too few ticks")?.saber.on;
    let parried = count_events(&blocker[1500..], Outcome::Parried);
    check(
        !away && parried > 0,
        format!(
            "mda: the {kind} lit after the quiet spell: {away}; held block parries {parried} blows"
        ),
    )
}

/// The companion the player leads (a creature joined to the party and
/// leading it), with seat 1 swinging at it: it parries only while seat 0
/// holds block, as the player's own character does. A creature the player
/// does not lead guards by itself (`creature_blocks`).
fn led_blocks(hold: &str) -> Result<(usize, bool), String> {
    let text = format!(
        "scenario probe\nrules mda\nseed 7\n\
         fighter 0 medium x=-400 defence=2 tiers=2 fp=100 hp=400\n\
         fighter 1 medium x=45 yaw=180 defence=2 tiers=2 fp=100 hp=400\n\
         creature medium faction=ally x=0 defence=2 tiers=2 fp=100 hp=400\n\
         begin\nlend c0\ntick 1 b1=attack\ntick 60 c0=0 c1=0\n\
         tick 1500 b1=attack c1=0 {hold}\n"
    );
    let ticks = play(&text)?;
    let them: Vec<Fighter> = ticks.iter().filter_map(creature).collect();
    let held = them.iter().any(|f| f.saber.duel.block_held);
    Ok((count_events(&them, Outcome::Parried), held))
}

fn led_companion_blocks() -> Result<String, String> {
    let (free, guarded) = (led_blocks("")?, led_blocks("h0=block")?);
    check(
        free == (0, false) && guarded.0 > 0 && guarded.1,
        format!(
            "mda: the led companion parries {} blows without block, {} holding block (block held: {})",
            free.0, guarded.0, guarded.1
        ),
    )
}

/// The companion the player leads, switched to the strong style with the
/// style button, trades blows with seat 1: the styles the companion fought
/// in after the switch, how many of its blows seat 1 took or parried, and
/// how many of seat 1's blows landed on it.
fn led_styles() -> Result<(Vec<Option<crate::combat::saber::Style>>, usize, usize), String> {
    let text = "scenario probe\nrules mda\nseed 7\n\
         fighter 0 medium x=-400 defence=2 tiers=2 fp=100 hp=400\n\
         fighter 1 medium x=45 yaw=180 defence=2 tiers=2 fp=100 hp=4000\n\
         creature medium faction=ally x=0 defence=2 tiers=2 fp=100 hp=4000\n\
         begin\nlend c0\ntick 60 c1=0\ntick 1 b0=style c1=0\ntick 60 c1=0\n\
         tick 3000 b0=attack b1=attack c1=0\n";
    let ticks = play(text)?;
    let led: Vec<Fighter> = ticks.iter().filter_map(creature).collect();
    let mut styles: Vec<_> = led.iter().skip(125).map(|f| f.saber.style).collect();
    styles.dedup();
    let landed =
        |them: &[Fighter]| count_events(them, Outcome::Hit) + count_events(them, Outcome::Critical);
    let seat1 = fighters(&ticks, 1);
    let met = landed(&seat1) + count_events(&seat1, Outcome::Parried);
    Ok((styles, met, landed(&led)))
}

/// The led companion keeps the style its player picked through a fight in
/// which blows land both ways, as the player's own character does.
fn led_companion_keeps_style() -> Result<String, String> {
    let (styles, met, landed) = led_styles()?;
    check(
        styles == [Some(crate::combat::saber::Style::Strong)] && met > 0 && landed > 0,
        format!(
            "mda: the led companion fights in {styles:?}; {met} of its blows met seat 1, \
             {landed} of seat 1's landed on it"
        ),
    )
}

/// Seat 0's kick key against seat 1 under MDA: floored with its saber out.
fn kicked() -> Result<String, String> {
    let ticks = play(&duel("advanced", "", "tick 150\ntick 1 h0=kick\ntick 200"))?;
    let victim = fighters(&ticks, 1);
    let floored = victim.iter().position(|f| f.saber.floored());
    let unlit = victim.iter().any(|f| !f.saber.on);
    check(
        floored.is_some() && unlit,
        format!(
            "advanced: the kick floors seat 1 at tick {} and its saber goes out ({unlit})",
            floored.map_or("never".into(), |at| at.to_string())
        ),
    )
}

/// How many hundredths of a hit point seat 1 (400 points at first) loses to one forward kick of
/// seat 0, a bare-handed fighter with `kicker`'s scenario keys, under the
/// Advanced rules.
fn kick_takes(kicker: &str) -> Result<i32, String> {
    let ticks = play(&format!(
        "scenario probe\nrules advanced\nseed 7\n\
         fighter 0 fists x=0 defence=2 tiers=2 fp=100 hp=400 {kicker}\n\
         fighter 1 fists x=45 yaw=180 defence=2 tiers=2 fp=100 hp=400\n\
         begin\ntick 60\ntick 1 h0=kick\ntick 200\n"
    ))?;
    let victim = fighters(&ticks, 1);
    let least = victim.iter().map(|f| f.hp).min().unwrap_or(0);
    Ok(victim.first().map_or(0, |f| f.hp) - least)
}

/// Seat 0, bare-handed under the Advanced rules at full Stamina, holds
/// kick for `hold_ms` against a bare-handed fighter just in front. Whether
/// seat 1 was knocked down, whether it staggered (`BOTH_PAIN1`), and how
/// much Stamina seat 0 lost in all.
fn bare_kick_held(hold_ms: i32) -> Result<(bool, bool, i32), String> {
    use crate::motion::Anim::BOTH_PAIN1;
    let ticks = play(&format!(
        "scenario probe\nrules advanced\nseed 7\n\
         fighter 0 fists x=0 defence=2 tiers=2 fp=100 hp=400\n\
         fighter 1 fists x=30 yaw=180 defence=2 tiers=2 fp=100 hp=400\n\
         begin\nduel 0 points={}\ntick 60\ntick {} h0=kick\ntick 200\n",
        rules::duel::meters::POINTS_MAX,
        ticks_for(hold_ms).max(1),
    ))?;
    let floored = fighters(&ticks, 1).iter().any(|f| f.saber.floored());
    let staggered = (ticks.iter())
        .filter_map(|tick| tick.own(crate::Seat(1))?.player)
        .any(|ps| ps.legs.anim == BOTH_PAIN1 || ps.torso.anim == BOTH_PAIN1);
    let points: Vec<i32> = (fighters(&ticks, 0).iter())
        .map(|f| i32::from(f.saber.duel.points))
        .collect();
    let lost = points
        .windows(2)
        .map(|pair| (pair[0] - pair[1]).max(0))
        .sum();
    Ok((floored, staggered, lost))
}

/// A tapped bare-handed kick is the quick kick: it staggers its target and
/// never knocks it down, and uses `kicks::BARE_USES` Stamina.
fn bare_quick_kick_staggers() -> Result<String, String> {
    let (floored, staggered, lost) = bare_kick_held(0)?;
    let uses = rules::duel::kicks::BARE_USES;
    check(
        !floored && staggered && lost == uses,
        format!(
            "a tapped kick: floors {floored}, staggers {staggered}, Stamina {lost} (the rules ask {uses})"
        ),
    )
}

/// A bare-handed kick held to a full charge (`kicks::CHARGE_MS`) throws
/// itself. It knocks its target down, and uses `kicks::CHARGE_MAX_USES`
/// Stamina more than the quick kick.
fn bare_charged_kick_floors() -> Result<String, String> {
    let kicks = &rules::DEFAULTS.duel.kicks;
    let (floored, _, lost) = bare_kick_held(i32::from(kicks.charge_ms[1]) + 50)?;
    let uses = kicks.bare_uses + kicks.charge_max_uses;
    check(
        floored && lost == uses,
        format!("a fully charged kick: floors {floored}, Stamina {lost} (the rules ask {uses})"),
    )
}

/// A bare-handed kick also deals what the kicker's Strength and Unarmed
/// Specialist add to a punch. A kicker with Strength 18 (+4) and Unarmed
/// Specialist III (3 dice of 1-4) takes at least 7 hit points (700) more with one
/// kick than a kicker with Strength 10 and no feat.
fn unarmed_kick_adds_strength_and_feat() -> Result<String, String> {
    let plain = kick_takes("")?;
    let strong = kick_takes("str=18 feats=214")?;
    let strength_only = kick_takes("str=18")?;
    check(
        plain > 0 && strong - plain >= 700 && strength_only > plain && strong > strength_only,
        format!(
            "advanced: a plain kick takes {plain} hundredths of a hit point, a strong \
             kicker's {strength_only}, a strong specialist's {strong}"
        ),
    )
}

/// Seat `n`'s legs' animation every tick of `ticks`.
fn legs(ticks: &[Snapshot], n: u8) -> Vec<crate::motion::Anim> {
    ticks
        .iter()
        .filter_map(|tick| tick.own(Seat(n)).and_then(|entity| entity.player))
        .map(|ps| ps.legs.anim)
        .collect()
}

/// Whether seat `n` was struck over `ticks`: it lost hit points, or was
/// knocked down, or was pushed from where it stood.
fn hurt(ticks: &[Snapshot], n: u8) -> bool {
    let all = fighters(ticks, n);
    let first = all.first().map_or(0, |f| f.hp);
    let at: Vec<[f32; 3]> = ticks
        .iter()
        .filter_map(|tick| tick.own(Seat(n)).and_then(|entity| entity.player))
        .map(|ps| ps.origin)
        .collect();
    let moved = at.first().is_some_and(|start| {
        at.iter()
            .any(|p| (p[0] - start[0]).hypot(p[1] - start[1]) > 8.0)
    });
    all.iter().any(|f| f.hp < first || f.saber.floored()) || moved
}

/// The split kick's checks: the probe's name, seat 0's fighter kind, where
/// the others stand (units to seat 0's left, + y, or right, − y), and the
/// kick its legs must play.
const SIDE_KICKS: [(&str, &str, &[i32], crate::motion::Anim); 3] = [
    (
        "split_kick_both_sides",
        "fists",
        &[32, -32],
        crate::motion::Anim::BOTH_A7_KICK_RL,
    ),
    (
        "side_kick_one_side",
        "fists",
        &[-32],
        crate::motion::Anim::BOTH_A7_KICK_R,
    ),
    (
        "split_kick_with_lit_saber",
        "medium",
        &[32, -32],
        crate::motion::Anim::BOTH_A7_KICK_RL,
    ),
];

/// Seat 0 of kind `kicker`, facing +x under the Advanced rules, kicks to
/// its right with a bare-handed fighter standing at each of `sides`. Its
/// legs play `want`, and every one standing beside it is hit.
fn side_kick(kicker: &str, sides: &[i32], want: crate::motion::Anim) -> Result<String, String> {
    let ticks = kick_right_between(kicker, sides)?;
    let played = legs(&ticks, 0);
    let kicked = played.contains(&want);
    let hit: Vec<bool> = (1..=sides.len() as u8).map(|n| hurt(&ticks, n)).collect();
    check(
        kicked && hit.iter().all(|h| *h),
        format!(
            "advanced: {kicker} kicks right with fighters at {sides:?}; plays {want:?}: {kicked}; \
             hit {hit:?}"
        ),
    )
}

/// How long (ms) the sim holds seat 0's legs in `anim`: their timer on
/// the first tick that shows it.
fn held_ms(ticks: &[Snapshot], anim: crate::motion::Anim) -> i32 {
    ticks
        .iter()
        .filter_map(|tick| tick.own(Seat(0)).and_then(|entity| entity.player))
        .find(|ps| ps.legs.anim == anim)
        .map_or(0, |ps| ps.legs.timer)
}

/// Seat 0 of kind `kicker` kicks to its right under the Advanced rules,
/// with bare-handed fighters at `sides` (y, units: + to its left, − to its
/// right); the ticks. Seat 0 looks at seat 1 (`duels`), so a turn faces it
/// along +x, between the others. A saber is lit by a swing first; fists
/// would punch, and the punch's round would keep the kick back.
fn kick_right_between(kicker: &str, sides: &[i32]) -> Result<Vec<Snapshot>, String> {
    kick_right_among(kicker, sides, "")
}

/// As `kick_right_between`, with `more` scenario lines for other fighters.
fn kick_right_among(kicker: &str, sides: &[i32], more: &str) -> Result<Vec<Snapshot>, String> {
    let others: String = sides
        .iter()
        .enumerate()
        .map(|(i, y)| {
            let yaw = if *y > 0 { -90 } else { 90 };
            format!(
                "fighter {} fists x=0 y={y} yaw={yaw} defence=2 tiers=2 fp=100 hp=400\n",
                i + 1
            )
        })
        .collect();
    let turn = if sides.first().is_some_and(|y| *y > 0) {
        -90
    } else {
        90
    };
    let light = if kicker == "fists" {
        String::new()
    } else {
        format!("tick 1 b0=attack t0={turn}\n")
    };
    play(&format!(
        "scenario probe\nrules advanced\nseed 7\n\
         fighter 0 {kicker} x=0 defence=2 tiers=2 fp=100 hp=400\n{others}{more}\
         begin\n{light}tick 200 t0={turn}\ntick 1 h0=kick r0=1 t0={turn}\ntick 250 t0={turn}\n"
    ))
}

/// Seat 0 with fists split-kicks between two fighters. The kick plays at
/// `kicks::SPLIT_SPEED_PCT` of its speed, so the sim holds the legs in it
/// for its length (the scenario's table, `duels::duel_anims`) × 100 / that,
/// less the step that shows it, and both are still hit.
fn split_kick_slowed() -> Result<String, String> {
    use crate::motion::Anim::BOTH_A7_KICK_RL;
    let table = super::duels::duel_anims(&super::duels::Missing::None)?;
    let length = table.get(BOTH_A7_KICK_RL).length_ms();
    let ticks = kick_right_between("fists", &[32, -32])?;
    let held = held_ms(&ticks, BOTH_A7_KICK_RL);
    let want = length * 100 / i32::from(rules::duel::kicks::SPLIT_SPEED_PCT);
    let hit = [1, 2].map(|n| hurt(&ticks, n));
    check(
        (0..=50).contains(&(want - held)) && hit == [true, true],
        format!(
            "advanced: the split kick ({length} ms in JA) is held {held} ms; the rules ask \
             {want}; hit {hit:?}"
        ),
    )
}

/// Punch blows (bare-handed weapon hits) on seats `seats` over `ticks`.
fn punch_blows(ticks: &[Snapshot], seats: std::ops::RangeInclusive<u8>) -> usize {
    seats
        .map(|n| {
            fighters(ticks, n)
                .iter()
                .flat_map(|f| f.events.iter().flatten().copied())
                .filter(|event| event.weapon == Some(crate::combat::Delivery::Unarmed))
                .map(|event| event.sequence)
                .collect::<std::collections::BTreeSet<_>>()
                .len()
        })
        .sum()
}

/// Seat 0 with fists split-kicks between two fighters, a third just in
/// front of it, and never punches. The kick is held longer than JA's (the
/// split kick's slowing), past the moment a punch's blow would land in a
/// round, and still no one takes a punch blow.
fn split_kick_no_punch_blow() -> Result<String, String> {
    let front = "fighter 3 fists x=30 yaw=180 defence=2 tiers=2 fp=100 hp=400\n";
    let ticks = kick_right_among("fists", &[32, -32], front)?;
    let kicked = legs(&ticks, 0).contains(&crate::motion::Anim::BOTH_A7_KICK_RL);
    let blows = punch_blows(&ticks, 1..=3);
    check(
        kicked && blows == 0,
        format!("advanced: a bare-handed split kick ({kicked}) deals {blows} punch blows"),
    )
}

/// The sim's skeleton (and so the view, which plays its pose) plays the
/// split kick at `kicks::SPLIT_SPEED_PCT` of a plain side kick's speed, on
/// the legs and on the torso, so the clip lasts as long as the sim holds it.
fn split_kick_posed_slowed() -> Result<String, String> {
    use crate::combat::saber::blades::Posed;
    use crate::motion::Anim::{BOTH_A7_KICK_R, BOTH_A7_KICK_RL};
    use crate::motion::{AnimInfo, AnimTable, MotionState};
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
        pose.follow(&ps, 1.0, &table, None, 1000);
        [pose.legs, pose.torso].map(|part| part.map_or(0.0, |s| s.playback.speed))
    };
    let side = speeds(BOTH_A7_KICK_R);
    let split = speeds(BOTH_A7_KICK_RL);
    let want = f32::from(rules::duel::kicks::SPLIT_SPEED_PCT) / 100.0;
    let slowed = (0..2).all(|i| side[i] > 0.0 && (split[i] / side[i] - want).abs() < 0.01);
    check(
        slowed,
        format!(
            "the posed split kick plays legs and torso at {split:?}, a side kick at {side:?}; want {want}×"
        ),
    )
}

/// Ticks that take at least `ms` (rounded up).
fn ticks_for(ms: i32) -> i32 {
    (ms * crate::rate::TICK_HZ as i32 + 999) / 1000
}

/// When (ms after the press) a seat's first punch, `BOTH_MELEE1`, lands in
/// the scenarios' table, and how long it plays.
fn punch_ms() -> Result<(i32, i32), String> {
    let table = super::duels::duel_anims(&super::duels::Missing::None)?;
    let length = table.get(crate::motion::Anim::BOTH_MELEE1).length_ms();
    Ok((length / 2, length))
}

/// Seat 0 of kind `kind` (fists or a stun baton) under `rules`, a
/// bare-handed fighter just in front of it and another just behind,
/// punches once and presses kick `after` ms later, holding attack `held`
/// ticks in all; the ticks.
fn punch_then_kick(
    rules: &str,
    kind: &str,
    after: i32,
    held: i32,
) -> Result<Vec<Snapshot>, String> {
    let wait = ticks_for(after).max(1);
    let rest = (held - wait - 1).max(0);
    let attack = if held > 0 { " b0=attack" } else { "" };
    play(&format!(
        "scenario probe\nrules {rules}\nseed 7\n\
         fighter 0 {kind} x=0 defence=2 tiers=2 fp=100 hp=400\n\
         fighter 1 fists x=30 yaw=180 defence=2 tiers=2 fp=100 hp=400\n\
         fighter 2 fists x=-30 defence=2 tiers=2 fp=100 hp=400\n\
         begin\ntick 200\ntick 1 b0=attack\ntick {wait}{attack}\ntick 1 h0=kick{attack}\n\
         tick {rest}{attack}\ntick 250\n"
    ))
}

/// The spin kick's checks: the probe's name, the rules, seat 0's kind,
/// when kick is pressed (in the punch's own terms), and whether the legs
/// must spin. A stun baton's blow is no punch, so no spin follows it.
const SPIN_PRESSES: [(&str, &str, &str, Press, bool); 5] = [
    (
        "punch_then_kick_spins",
        "advanced",
        "fists",
        Press::AfterHit,
        true,
    ),
    (
        "kick_before_punch_hit_ignored",
        "advanced",
        "fists",
        Press::BeforeHit,
        false,
    ),
    (
        "kick_after_window_is_plain",
        "advanced",
        "fists",
        Press::Late,
        false,
    ),
    ("spin_under_ja_rules", "ja", "fists", Press::AfterHit, true),
    (
        "no_spin_after_baton",
        "advanced",
        "baton",
        Press::AfterHit,
        false,
    ),
];

/// When kick is pressed against a punch.
#[derive(Debug, Clone, Copy)]
enum Press {
    /// 50 ms after the punch's hit moment.
    AfterHit,
    /// 50 ms after the punch starts, before its hit.
    BeforeHit,
    /// 100 ms after the spin's window closes, the punch over.
    Late,
}

/// Seat 0 punches and presses kick as `press` says, under `rules`: its
/// legs spin (`BOTH_A7_KICK_S`) if and only if `spins`. No other kick
/// plays during the punch. After the spin's window the punch is over under
/// the Advanced rules, so a plain kick may play then.
fn spin_press(rules: &str, kind: &str, press: Press, spins: bool) -> Result<String, String> {
    use crate::motion::Anim::BOTH_A7_KICK_S;
    let (hit, length) = punch_ms()?;
    let after = match press {
        Press::AfterHit => hit + 50,
        Press::BeforeHit => 50,
        Press::Late => length + rules::duel::kicks::SPIN_WINDOW_MS as i32 + 100,
    };
    let ticks = punch_then_kick(rules, kind, after, 0)?;
    let played = legs(&ticks, 0);
    let spun = played.contains(&BOTH_A7_KICK_S);
    let other = !matches!(press, Press::Late)
        && played
            .iter()
            .any(|anim| crate::motion::is_kick(*anim) && *anim != BOTH_A7_KICK_S);
    check(
        spun == spins && !other,
        format!(
            "{rules}, {kind}: kick {after} ms after a punch ({hit} ms to its hit, {length} long) spins {spun}, other kick {other}"
        ),
    )
}

/// Seat 0 punches, then spin-kicks just after the punch's hit. The fighter
/// in front is struck by the kick and takes exactly one punch blow. (The
/// scenarios' made-up spin kick is shorter than the spin's strikes, so the
/// spin all around is `spin_kick_turns_all_around`'s.)
fn spin_kick_one_punch_blow() -> Result<String, String> {
    let (hit, _) = punch_ms()?;
    let ticks = punch_then_kick("advanced", "fists", hit + 50, 0)?;
    let struck = hurt(&ticks, 1);
    let blows = punch_blows(&ticks, 1..=1);
    check(
        struck && blows == 1,
        format!(
            "advanced: the spin kick strikes the one in front ({struck}); punch blows on it {blows}"
        ),
    )
}

/// Seat 0 with fists under `rules`, a bare-handed fighter of `hp` HP just
/// in front, presses attack as `keys` say (scenario tick lines for seat 0,
/// after 200 still ticks); the ticks.
fn fists_with(rules: &str, hp: i32, keys: &str) -> Result<Vec<Snapshot>, String> {
    play(&format!(
        "scenario probe\nrules {rules}\nseed 7\n\
         fighter 0 fists x=0 defence=2 tiers=2 fp=100 hp=400\n\
         fighter 1 fists x=30 yaw=180 defence=2 tiers=2 fp=100 hp={hp}\n\
         begin\ntick 200\n{keys}"
    ))
}

/// When (sim ms) each of seat 0's punches began, in order.
fn punches_at(ticks: &[Snapshot]) -> Vec<u64> {
    let mut at: Vec<u64> = fighters(ticks, 0)
        .iter()
        .map(|f| f.punched_at)
        .filter(|at| *at > 0)
        .collect();
    at.dedup();
    at
}

/// How long the scenarios' punches play (`duels::duel_anims`): the left's
/// and the right's.
fn punch_lengths() -> Result<[i32; 2], String> {
    let table = super::duels::duel_anims(&super::duels::Missing::None)?;
    Ok([
        crate::motion::Anim::BOTH_MELEE1,
        crate::motion::Anim::BOTH_MELEE2,
    ]
    .map(|anim| table.get(anim).length_ms()))
}

/// Seat 0 clicks attack every 80 ms for 3 s. Under the Advanced rules each
/// punch follows the last as soon as its clip ends, left then right; under
/// JA's rules it punches once in the round.
fn punches_chain_on_clicks() -> Result<String, String> {
    let clicks = "tick 1 b0=attack\ntick 9\n".repeat(37);
    let [left, right] = punch_lengths()?;
    let mut found = Vec::new();
    let mut ok = true;
    for rules in ["advanced", "ja"] {
        let at = punches_at(&fists_with(rules, 400, &clicks)?);
        let gaps: Vec<i64> = at.windows(2).map(|w| w[1] as i64 - w[0] as i64).collect();
        // Each gap is the punch before's clip, to within a step either way
        // (a step's overrun carries into the next punch).
        let chained = gaps.iter().enumerate().all(|(n, gap)| {
            let length = if n % 2 == 0 { left } else { right };
            (gap - i64::from(length)).abs() <= 8
        });
        ok &= at.len() >= 3 && chained;
        found.push(format!("{rules}: {} punches, gaps {gaps:?} ms", at.len()));
    }
    check(
        ok,
        format!(
            "clicks every 80 ms for 3 s; punches {left} and {right} ms long: {}",
            found.join("; ")
        ),
    )
}

/// Under the Advanced rules a click made during a punch, and let go before
/// it ends, throws the next punch as soon as the first one ends. Nothing
/// more follows.
fn click_during_punch_kept() -> Result<String, String> {
    let [left, _] = punch_lengths()?;
    let mid = ticks_for(left / 2);
    let keys = format!("tick 1 b0=attack\ntick {mid}\ntick 1 b0=attack\ntick 400\n");
    let at = punches_at(&fists_with("advanced", 400, &keys)?);
    let gap = at
        .get(1)
        .zip(at.first())
        .map(|(b, a)| *b as i64 - *a as i64);
    check(
        at.len() == 2 && gap.is_some_and(|gap| (gap - i64::from(left)).abs() <= 8),
        format!(
            "a click {} ms into a {left} ms punch: {} punches, the second {gap:?} ms after the first",
            mid * 1000 / crate::rate::TICK_HZ as i32,
            at.len()
        ),
    )
}

/// Seat 0 holds attack for 90 s against a fighter of 2000 HP under each
/// rule set. The Advanced rules' chained punches deal about what JA's one
/// punch a round deals (within a fifth), though many more blows land.
fn chained_damage_per_round() -> Result<String, String> {
    let held = format!("tick {} b0=attack\n", ticks_for(90_000));
    let mut lost = Vec::new();
    for rules in ["advanced", "ja"] {
        let ticks = fists_with(rules, 2000, &held)?;
        let hp = fighters(&ticks, 1).iter().map(|f| f.hp).collect::<Vec<_>>();
        let taken = hp.first().zip(hp.last()).map_or(0, |(a, b)| a - b);
        lost.push((rules, taken, punches_at(&ticks).len()));
    }
    let [(_, chained, many), (_, round, few)] = lost[..] else {
        return Err("two runs".into());
    };
    let ratio = f64::from(chained) / f64::from(round.max(1));
    check(
        (0.8..=1.25).contains(&ratio) && many == few && many >= 60,
        format!(
            "90 s of attack held: advanced {many} punches dealt {} HP, JA {few} punches dealt {} HP (ratio {ratio:.2})",
            chained / 100,
            round / 100
        ),
    )
}

/// JA's spin kick (`BOTH_A7_KICK_S`, 1.7 s) strikes ahead as it begins and
/// turns a whole circle, behind and both sides included (`kick::kick`).
fn spin_kick_turns_all_around() -> Result<String, String> {
    use crate::combat::saber::kick;
    use crate::motion::{AnimInfo, AnimTable};
    let table = AnimTable::from_lookup(|_| {
        Some(AnimInfo {
            first_frame: 1,
            frames: 34,
            frame_lerp: 50,
            feet: Some([[0.0, 6.0], [0.0, -6.0]]),
            looping: false,
        })
    });
    let mut ps = crate::motion::MotionState::standing([0.0; 3], 0.0);
    ps.legs.anim = crate::motion::Anim::BOTH_A7_KICK_S;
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

/// Seat 0 holds attack and spin-kicks just after the first punch's hit.
/// Its second punch starts no earlier than the later of the first punch's
/// end (its clip, as punches chain under the Advanced rules) and the spin
/// kick's end.
fn next_punch_waits_for_kick() -> Result<String, String> {
    use crate::motion::Anim::{BOTH_A7_KICK_S, BOTH_MELEE2};
    let (hit, length) = punch_ms()?;
    let ticks = punch_then_kick("advanced", "fists", hit + 50, ticks_for(6000))?;
    let table = super::duels::duel_anims(&super::duels::Missing::None)?;
    let spin = u64::try_from(table.get(BOTH_A7_KICK_S).length_ms()).unwrap_or(0);
    let at = |anim| {
        ticks.iter().find_map(|tick| {
            let ps = tick.own(Seat(0)).and_then(|entity| entity.player)?;
            (ps.legs.anim == anim || ps.torso.anim == anim).then_some(tick.time_ms)
        })
    };
    let first = ticks
        .iter()
        .find(|tick| seat(tick, 0).is_some_and(|f| f.weapon_wait_ms > 0))
        .map(|tick| tick.time_ms);
    let (Some(first), Some(kicked), Some(second)) = (first, at(BOTH_A7_KICK_S), at(BOTH_MELEE2))
    else {
        return check(
            false,
            "advanced: no punch, spin kick or second punch".into(),
        );
    };
    let punched = u64::try_from(length).unwrap_or(0);
    let earliest = (first + punched).max(kicked + spin);
    check(
        second + 20 >= earliest,
        format!(
            "advanced: punch at {first}, spin kick at {kicked} ({spin} ms), second punch at {second}; not before {earliest}"
        ),
    )
}

/// The kicks whose Stamina is read: the probe's name, how far in front of
/// seat 0 seat 1 stands, and whether seat 0 puts its saber out before the
/// kick, so that it kicks with the whole body. Seat 1 stands within reach
/// of the kick, which knocks it down, or out of reach.
const KICK_USES: [(&str, u32, bool); 3] = [
    ("kick_uses_stamina_on_a_miss", MISSED, false),
    ("unlit_kick_uses_stamina_on_a_miss", MISSED, true),
    ("kick_that_hits_regains_no_stamina", 45, false),
];

/// How far away seat 1 stands for a kick that misses it (units).
const MISSED: u32 = 400;

/// How many ticks a kick probe plays after the press of the kick key. A
/// kick that hits meets its victim about 50 ticks after the press.
const KICK_TICKS: usize = 80;

/// Seat 0 kicks once under the Advanced rules, at seat 1 `x` units in
/// front of it, with its saber `unlit` or not. Seat 0 loses
/// `kicks::USES` Stamina, whether or not the kick hits, and regains nothing
/// when it hits (`gains::KICK`).
fn kick_uses(x: u32, unlit: bool) -> Result<String, String> {
    let dark = if unlit { "saber 0 on=0\ntick 10\n" } else { "" };
    let text = format!(
        "scenario probe\nrules advanced\nseed 7\n\
         fighter 0 medium x=0 defence=2 tiers=2 fp=100 hp=400\n\
         fighter 1 medium x={x} yaw=180 defence=2 tiers=2 fp=100 hp=400\n\
         begin\ntick 1 b0=attack b1=attack\ntick 210\n{dark}tick 1 h0=kick\ntick {KICK_TICKS}\n"
    );
    let ticks = play(&text)?;
    let kicker = fighters(&ticks, 0);
    let pressed = kicker
        .len()
        .checked_sub(KICK_TICKS + 2)
        .ok_or("too few ticks")?;
    let before = meter(&kicker[pressed]);
    let least = kicker[pressed..].iter().map(meter).min().unwrap_or(before);
    let lit = kicker[pressed].saber.on;
    let lost = before - least;
    let floored = fighters(&ticks, 1).iter().any(|f| f.saber.floored());
    check(
        lost == rules::duel::kicks::USES
            && rules::duel::gains::KICK == 0
            && lit != unlit
            && floored == (x != MISSED),
        format!(
            "advanced: seat 0, saber lit {lit}, kicks at seat 1 {x} units away (floored {floored}); \
             Stamina {before} -> {least}, lost {lost}"
        ),
    )
}

/// The kicks tried with little Stamina: the probe's name, seat 0's Stamina
/// at the press of the kick key, and whether the kick must start.
const KICK_NEEDS: [(&str, u8, bool); 2] = [
    (
        "kick_needs_its_stamina",
        rules::duel::kicks::USES as u8 - 1,
        false,
    ),
    (
        "kick_with_just_its_stamina",
        rules::duel::kicks::USES as u8,
        true,
    ),
];

/// Seat 0 presses the kick key once under the Advanced rules with `points`
/// Stamina, with seat 1 out of reach. A fighter with fewer than
/// `kicks::USES` Stamina does not kick and keeps its Stamina. With
/// `kicks::USES` it kicks and is left with none.
fn kick_needs(points: u8, kicks: bool) -> Result<String, String> {
    let text = format!(
        "scenario probe\nrules advanced\nseed 7\n\
         fighter 0 medium x=0 defence=2 tiers=2 fp=100 hp=400\n\
         fighter 1 medium x={MISSED} yaw=180 defence=2 tiers=2 fp=100 hp=400\n\
         begin\ntick 1 b0=attack b1=attack\ntick 210\nduel 0 points={points}\n\
         tick 1 h0=kick\ntick {KICK_TICKS}\n"
    );
    let ticks = play(&text)?;
    let kicker = fighters(&ticks, 0);
    let pressed = kicker
        .len()
        .checked_sub(KICK_TICKS + 1)
        .ok_or("too few ticks")?;
    let after = &kicker[pressed..];
    let kicked = after.iter().any(|f| f.saber.current_move.kick());
    let least = after.iter().map(meter).min().unwrap_or(0);
    let want = if kicks {
        i32::from(points) - rules::duel::kicks::USES
    } else {
        i32::from(points)
    };
    check(
        kicked == kicks && least == want,
        format!(
            "advanced: seat 0 presses kick with {points} Stamina: kicked {kicked}, its Stamina \
             fell to {least}, expected kicked {kicks} and {want}"
        ),
    )
}

/// The times (ms) at which seat `n` changed as `became` tells, from one
/// tick to the next (`became(before, after)`).
fn changes(ticks: &[Snapshot], n: u8, became: impl Fn(&Fighter, &Fighter) -> bool) -> Vec<u64> {
    let seat = fighters(ticks, n);
    seat.windows(2)
        .zip(&ticks[1..])
        .filter(|(pair, _)| became(&pair[0], &pair[1]))
        .map(|(_, tick)| tick.time_ms)
        .collect()
}

/// A kick move began between `before` and `after`.
fn kick_began(before: &Fighter, after: &Fighter) -> bool {
    after.saber.current_move.kick() && !before.saber.current_move.kick()
}

/// The most kicks a fighter with full Stamina may start one after the
/// other under the Advanced rules. More would make kicking as fast as the
/// key allows a way to win (`kjk combat duel --only kick_spam`).
const KICKS_IN_A_ROW: usize = 2;

/// Seat 0, a fighter of level 12 with its full 84 Stamina, presses the kick
/// key under the Advanced rules every other tick for ten kicks' time, with
/// nobody in reach. It starts no more than `KICKS_IN_A_ROW` kicks before its
/// Stamina runs too low for another.
fn kicks_run_dry() -> Result<String, String> {
    let presses = times("tick 1 h0=kick\ntick 1", KICK_TICKS * 5);
    let text = format!(
        "scenario probe\nrules advanced\nseed 7\n\
         fighter 0 medium x=0 defence=2 tiers=2 fp=100 hp=400 level=12\n\
         fighter 1 medium x={MISSED} yaw=180 defence=2 tiers=2 fp=100 hp=400\n\
         begin\ntick 1 b0=attack b1=attack\ntick 210\n{presses}\n"
    );
    let ticks = play(&text)?;
    let full = fighters(&ticks, 0).first().map(meter).unwrap_or(0);
    let kicks = changes(&ticks, 0, kick_began).len();
    check(
        full == 84 && kicks <= KICKS_IN_A_ROW,
        format!("advanced: seat 0 started {kicks} kicks in a row from {full} Stamina"),
    )
}

/// Seat 0 kicks seat 1 down under the Advanced rules. Seat 1 gets up with
/// the Force and does nothing else, so its saber stays off. Both are put
/// back where they began, and seat 0 kicks seat 1 again within
/// `kicks::PLAYER_GUARD_MS` of the first knockdown. Both kicks land, and
/// only the first knocks seat 1 down.
fn kicked_player_guards() -> Result<String, String> {
    let up = times("tick 1 u1=1\ntick 1", 125);
    let kick = times("tick 1 h0=kick\ntick 1", 10);
    let z = 0.125 - crate::motion::SOLE_Z;
    let text = format!(
        "scenario probe\nrules advanced\nseed 7\n\
         fighter 0 staff x=0 defence=2 tiers=2 fp=100 hp=400 level=20\n\
         fighter 1 medium x=45 yaw=180 defence=2 tiers=2 fp=100 hp=400\n\
         begin\ntick 1 b0=attack b1=attack\ntick 60\ntick 1 h0=kick\ntick {KICK_TICKS}\n\
         {up}\nplace 0 0 0 {z} 0\nplace 1 45 0 {z} 180\n{kick}\ntick {KICK_TICKS}\n"
    );
    let ticks = play(&text)?;
    let landed = changes(&ticks, 0, |before, after| {
        after.saber.kicked.is_some() && after.saber.kicked != before.saber.kicked
    });
    let downs = changes(&ticks, 1, |before, after| {
        after.saber.floored() && !before.saber.floored()
    });
    let starts = changes(&ticks, 0, kick_began).len();
    let within = match (downs.first(), landed.get(1)) {
        (Some(down), Some(second)) => second - down <= rules::duel::kicks::PLAYER_GUARD_MS,
        _ => false,
    };
    check(
        landed.len() == 2 && downs.len() == 1 && within,
        format!(
            "advanced: seat 0 started {starts} kicks, they landed at {landed:?} ms, and seat 1 went down at {downs:?} ms",
        ),
    )
}

/// What a press of the keys starts (`key_moves`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Started {
    Throw,
    Kick,
    Kata,
    Nothing,
}

/// The moves the kick key and the alternate attack start: the probe's
/// name, seat 0's fighter (the rules, its kind and the level of the saber
/// throw it knows, 0 for none), the keys it presses for 3 ticks, and what
/// they must start. Under JA's rules the alternate attack throws a single
/// saber and kicks with the staff, and the kick key kicks with the staff
/// as well. Under the Advanced rules the alternate attack throws a
/// lightsaber of any style and never kicks, and with attack it starts the
/// kata.
const KEY_MOVES: [(&str, &str, &str, Started); 10] = [
    ("ja_alt_throws", "ja medium 2", "b0=alt", Started::Throw),
    (
        "ja_staff_alt_kicks",
        "ja staff 2",
        "b0=alt f0=127",
        Started::Kick,
    ),
    (
        "ja_staff_kick_key_kicks",
        "ja staff 2",
        "h0=kick f0=127",
        Started::Kick,
    ),
    (
        "ja_kick_key_needs_a_staff",
        "ja medium 2",
        "h0=kick f0=127",
        Started::Nothing,
    ),
    (
        "advanced_alt_throws",
        "advanced medium 2",
        "b0=alt",
        Started::Throw,
    ),
    (
        "advanced_staff_alt_throws",
        "advanced staff 2",
        "b0=alt f0=127",
        Started::Throw,
    ),
    (
        "advanced_staff_alt_never_kicks",
        "advanced staff 0",
        "b0=alt f0=127",
        Started::Nothing,
    ),
    (
        "advanced_vibroblade_alt_does_nothing",
        "advanced vibroblade 2",
        "b0=alt",
        Started::Nothing,
    ),
    (
        "advanced_alt_with_attack_starts_kata",
        "advanced medium 2",
        "b0=attack+alt",
        Started::Kata,
    ),
    (
        "advanced_staff_kick_key_kicks",
        "advanced staff 0",
        "h0=kick f0=127",
        Started::Kick,
    ),
];

/// Seat 0, the `fighter` of a `KEY_MOVES` row, draws its weapon, waits for
/// the swing to end and presses `keys` for 3 ticks, with seat 1 far out of
/// reach. What the press started must be `want`.
fn key_moves(fighter: &str, keys: &str, want: Started) -> Result<String, String> {
    let [rules, kind, throw]: [&str; 3] = fighter
        .split(' ')
        .collect::<Vec<_>>()
        .try_into()
        .map_err(|_| format!("fighter {fighter}: not rules, kind and throw level"))?;
    let text = format!(
        "scenario probe\nrules {rules}\nseed 7\n\
         fighter 0 {kind} x=0 defence=2 tiers=2 fp=100 hp=400 throw={throw}\n\
         fighter 1 medium x={MISSED} yaw=180 defence=2 tiers=2 fp=100 hp=400\n\
         begin\ntick 1 b0=attack\ntick 210\ntick 3 {keys}\ntick {KICK_TICKS}\n"
    );
    let ticks = play(&text)?;
    let seat = fighters(&ticks, 0);
    let pressed = seat
        .len()
        .checked_sub(KICK_TICKS + 3)
        .ok_or("too few ticks")?;
    let after = &seat[pressed..];
    let started = [
        (
            Started::Throw,
            after.iter().any(|f| f.saber.thrown.is_some()),
        ),
        (
            Started::Kick,
            after.iter().any(|f| f.saber.current_move.kick()),
        ),
        (
            Started::Kata,
            after.iter().any(|f| f.saber.current_move.kata()),
        ),
    ];
    let seen: Vec<Started> = started
        .iter()
        .filter(|(_, seen)| *seen)
        .map(|(move_, _)| *move_)
        .collect();
    let got = match seen.as_slice() {
        [] => Started::Nothing,
        [one] => *one,
        _ => return Err(format!("{rules}: {kind} pressing {keys} started {seen:?}")),
    };
    check(
        got == want,
        format!(
            "{rules}: {kind} with throw level {throw} pressing {keys} started {got:?}, expected {want:?}"
        ),
    )
}

/// How a kick ends for an NPC, read directly with the roll forced: the
/// NPC's kick guard, whether it guards, whether it is tired, the forced
/// roll, the chance the rule asks the roll for (none when nothing is
/// drawn), and how the kick ends.
fn npc_kick_rolls() -> Result<String, String> {
    use crate::combat::saber::duel::exchange::{Kicked, npc_kicked};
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
            let got = npc_kicked(kick_guard, guards, tired, |percent| {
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
                "all {} rows: the guard breaks {GUARD_BREAK}% of the time, and an NPC that does \
                 not guard is knocked down {}% of the time, or {}% when tired",
                rows.len(),
                DOWN_CHANCE[0],
                DOWN_CHANCE[1]
            ),
            false => wrong.join("; "),
        },
    )
}

/// Which NPCs actively guard against a kick (`exchange::guards_kick`), and
/// so how a kick ends for them with the roll forced to succeed. A fresh NPC
/// standing ready guards, and its guard breaks. A fresh NPC in the middle
/// of its swing, its bounce or its stagger does not guard, so the kick
/// knocks it down by the fresh chance and never breaks a guard. A tired NPC
/// standing ready is knocked down by the tired chance.
fn npc_kick_guards() -> Result<String, String> {
    use crate::combat::saber::duel::exchange::{Kicked, guards_kick, npc_kicked};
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
    let wrong: Vec<String> = (rows.iter())
        .filter_map(|&(name, tired, mv, asked, want)| {
            let mut drawn = None;
            let guards = guards_kick(true, tired, mv);
            let got = npc_kicked(false, guards, tired, |percent| {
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

/// The seeds the guarding NPC is kicked under.
const KICK_SEEDS: u64 = 20;

/// Seat 0 kicks a hostile creature with a lit saber that rests and does not
/// swing, so that it guards, under each of `KICK_SEEDS` seeds. Seat 0 loses
/// `kicks::USES` Stamina for each kick. The kick never knocks the
/// creature down. The drain tells how each kick ended. A broken guard
/// loses `kicks::DRAINS[1]` Stamina, and an absorbed kick loses
/// `kicks::DRAINS[0]`. Some seeds break the guard, and others do not.
fn guarding_npc_kicked() -> Result<String, String> {
    let [absorbed, broken] = rules::duel::kicks::DRAINS;
    let (mut drains, mut kicks, mut lit) = (Vec::new(), Vec::new(), Vec::new());
    let mut floored = 0;
    for seed in 1..=KICK_SEEDS {
        let text = format!(
            "scenario probe\nrules advanced\nseed {seed}\n\
             fighter 0 medium x=0 defence=2 tiers=2 fp=100 hp=400\n\
             creature medium x=45 yaw=180 defence=2 tiers=2 fp=100 hp=400\n\
             begin\nduel c0 rest=10000\ntick 1 b0=attack c0=0\ntick 210 c0=0\n\
             tick 1 h0=kick c0=0\ntick {KICK_TICKS} c0=0\n"
        );
        let ticks = play(&text)?;
        let them: Vec<Fighter> = ticks.iter().filter_map(creature).collect();
        let kicker = fighters(&ticks, 0);
        let start = kicker
            .len()
            .checked_sub(KICK_TICKS + 2)
            .ok_or("too few ticks")?;
        kicks.push(meter(&kicker[start]) - kicker[start..].iter().map(meter).min().unwrap_or(0));
        lit.push(them.last().is_some_and(|f| f.saber.on));
        let kicked = them
            .len()
            .checked_sub(KICK_TICKS + 1)
            .ok_or("too few ticks")?;
        let before = meter(&them[kicked]);
        let least = them[kicked..].iter().map(meter).min().unwrap_or(before);
        floored += usize::from(them[kicked..].iter().any(|f| f.saber.floored()));
        drains.push(before - least);
    }
    let count = |drain: i32| drains.iter().filter(|&&d| d == drain).count();
    let (kept, breaks) = (count(absorbed), count(broken));
    check(
        floored == 0
            && breaks > 0
            && kept > 0
            && kept + breaks == drains.len()
            && kicks.iter().all(|&lost| lost == rules::duel::kicks::USES)
            && lit.iter().all(|&lit| lit),
        format!(
            "advanced: over {KICK_SEEDS} seeds the guarding creature lost {drains:?} Stamina: \
             {breaks} broken guards, {kept} absorbed kicks, {floored} knocked down; the kicker \
             lost {kicks:?}; the creature's saber lit {lit:?}"
        ),
    )
}

/// The tired roll probes: the probe's name, seat 1's Stamina before it is
/// kicked down (none for full), the keys it then presses while it lies, and
/// whether it must roll away and whether it must get up with the Force.
const DOWN_KEYS: [(&str, Option<u8>, &str, bool, bool); 4] = [
    (
        "tired_player_rolls_from_the_ground",
        Some(5),
        "f1=1",
        true,
        false,
    ),
    (
        "fresh_player_rolls_from_the_ground",
        None,
        "f1=1",
        true,
        false,
    ),
    (
        "tired_player_has_no_force_getup",
        Some(5),
        "u1=1",
        false,
        false,
    ),
    ("fresh_player_has_force_getup", None, "u1=1", false, true),
];

/// Seat 0 kicks seat 1 down under the Advanced rules, with seat 1's
/// Stamina set to `points`. While seat 1 lies, it presses `keys`. Whether it
/// rolls away and whether it gets up with the Force or acrobatically. A
/// tired player can roll away but cannot use the Force get-up.
fn gets_up(points: Option<u8>, keys: &str, roll: bool, force: bool) -> Result<String, String> {
    use crate::combat::saber::Getup;
    use crate::motion::Anim;
    let tired = points.map_or(String::new(), |points| format!("duel 1 points={points}\n"));
    let then = format!("tick 150\n{tired}tick 1 h0=kick\ntick 20\n{tired}tick 300 {keys}");
    let ticks = play(&duel("advanced", "", &then))?;
    let lying = fighters(&ticks, 1);
    let down = lying.iter().any(|f| f.saber.floored());
    let rolls = [
        Anim::BOTH_GETUP_BROLL_F,
        Anim::BOTH_GETUP_BROLL_B,
        Anim::BOTH_GETUP_BROLL_L,
        Anim::BOTH_GETUP_BROLL_R,
    ];
    let rolled = (ticks.iter())
        .filter_map(|t| t.own(Seat(1))?.player)
        .any(|ps| rolls.contains(&ps.legs.anim));
    let forced = (lying.iter()).any(|f| matches!(f.saber.getup, Getup::Force | Getup::Quick));
    check(
        down && (rolled, forced) == (roll, force),
        format!(
            "advanced: seat 1 with Stamina {points:?} kicked down ({down}) and holding {keys}: \
             rolled {rolled}, got up with the Force {forced}"
        ),
    )
}

/// The most a blocker's hilt wore over `ticks`, how often it parried, and
/// the tick it broke.
fn wore(ticks: &[Fighter]) -> (u16, usize, Option<usize>) {
    let worn = ticks.iter().map(|f| f.saber.duel.wear).max().unwrap_or(0);
    let broke = ticks.iter().position(|f| f.saber.duel.broken);
    (worn, count_events(ticks, Outcome::Parried), broke)
}

/// A strong-style attacker against a creature's staff already worn to 90
/// (MDA): the hilt wears through and breaks, and fights on with one blade.
fn staff_breaks() -> Result<String, String> {
    let text = "scenario probe\nrules advanced\nseed 7\n\
                fighter 0 strong x=0 defence=2 tiers=2 fp=100 hp=400\n\
                creature staff x=45 yaw=180 defence=2 tiers=2 fp=100 hp=400\n\
                begin\nduel c0 wear=90\ntick 9000 b0=attack c0=0\n";
    let them: Vec<Fighter> = play(text)?.iter().filter_map(creature).collect();
    let (worn, parried, broke) = wore(&them);
    check(
        broke.is_some(),
        format!(
            "advanced: the creature's staff wears from 90 to {worn} over {parried} parries, breaking at tick {}",
            broke.map_or("never".into(), |at| at.to_string())
        ),
    )
}

/// The same against a player's staff held in block: a player's hilt never
/// wears (`duel.wear.who`, creatures' only).
fn player_staff_holds() -> Result<String, String> {
    let then = "duel 1 wear=90\ntick 3000 b0=attack h1=block";
    let blocker = fighters(
        &play(&duel_of("advanced", ["strong", "staff"], "", then))?,
        1,
    );
    let (worn, parried, broke) = wore(&blocker);
    check(
        parried > 0 && worn == 90 && broke.is_none(),
        format!(
            "advanced: the player's staff parries {parried} times and stays at {worn}, broken {}",
            broke.is_some()
        ),
    )
}

/// Both seats swinging at each other with equal power under `rules`, over
/// several seeds: a saber lock starts (the setting's chance on each clash
/// that tries one).
fn locks(rules: &str) -> Result<String, String> {
    let (mut clashes, mut tried) = (0, 0);
    for seed in 1..=LOCK_SEEDS {
        tried = seed;
        let more = format!("seed {seed}");
        let ticks = play(&duel(rules, &more, "tick 3000 b0=attack b1=attack"))?;
        let (one, two) = (fighters(&ticks, 0), fighters(&ticks, 1));
        clashes += count_events(&one, Outcome::Parried);
        if let Some(at) = one
            .iter()
            .zip(&two)
            .position(|(a, b)| a.saber.lock.is_some() && b.saber.lock.is_some())
        {
            return check(
                true,
                format!("{rules}: locked at tick {at} of seed {seed}, after {clashes} blows met"),
            );
        }
    }
    check(
        false,
        format!("{rules}: {clashes} blows met over {tried} seeds, never a lock"),
    )
}

/// Seat 0 running forward for `RUN_TICKS` with block held, and again
/// without it, its foe far away: the held block counts as held on every
/// tick its legs run, and the run covers the same ground (no sprint).
fn runs_blocking() -> Result<String, String> {
    let run = |hold: &str| -> Result<(f32, usize, usize), String> {
        let script = format!(
            "scenario probe\nrules advanced\nseed 7\n\
             fighter 0 medium x=0 defence=2 tiers=2 fp=100 hp=400\n\
             fighter 1 medium x=4000 yaw=180 defence=2 tiers=2 fp=100 hp=400\n\
             begin\ntick 1 b0=attack b1=attack\ntick 60\ntick {RUN_TICKS} f0=127 {hold}\n"
        );
        let ticks = play(&script)?;
        let runner: Vec<_> = ticks[SETTLED..]
            .iter()
            .filter_map(|tick| tick.own(Seat(0)))
            .collect();
        let at = |entity: Option<&&crate::snapshot::EntityState>| {
            entity
                .and_then(|entity| entity.player.as_ref())
                .map(|ps| ps.origin)
                .ok_or("no ticks")
        };
        let (first, last) = (at(runner.first())?, at(runner.last())?);
        let running = runner.iter().filter(|entity| {
            entity
                .player
                .as_ref()
                .is_some_and(|ps| crate::motion::anim::is_run(ps.legs.anim))
        });
        let held = running
            .clone()
            .filter(|entity| entity.fighter.is_some_and(|f| f.saber.duel.block_held))
            .count();
        let covered = crate::math::flat_length(crate::math::sub(last, first));
        Ok((covered, running.count(), held))
    };
    let (plain, _, _) = run("")?;
    let (blocking, ran, held) = run("h0=block")?;
    check(
        ran > 0 && held == ran && (blocking - plain).abs() <= plain * 0.01,
        format!(
            "advanced: running {ran} ticks with block held, held on {held}; {blocking:.0} units \
             covered, {plain:.0} without block"
        ),
    )
}

/// The ticks `runs_blocking` runs for.
const RUN_TICKS: usize = 120;

/// The seeds `locks` tries.
const LOCK_SEEDS: u64 = 120;

/// The most Stamina a character can hold, by their level
/// (`standing::cap`).
fn cap_by_level() -> Result<String, String> {
    use crate::combat::saber::duel::standing::cap;
    let rows = [(0u8, 60u8), (1, 62), (20, 100), (50, 100)];
    let (right, said) = rule_rows(&rows, cap);
    check(
        right,
        format!("advanced: the maximum Stamina by level, {said}"),
    )
}

/// How long a character waits for Stamina to come back, by their
/// Constitution modifier (`standing::refill_wait`, thousandths of the
/// usual wait).
fn refill_by_constitution() -> Result<String, String> {
    use crate::combat::saber::duel::standing::refill_wait;
    let rows = [
        (0i32, 1000i64),
        (4, 800),
        (-5, 1250),
        (30, 500),
        (-30, 1500),
    ];
    let (right, said) = rule_rows(&rows, refill_wait);
    check(
        right,
        format!("advanced: the refill wait in thousandths by Constitution modifier, {said}"),
    )
}

/// How long the perfect block window stays open, by the difficulty's own
/// window and the character's Reflex save (`standing::window_ms`).
fn window_by_reflex() -> Result<String, String> {
    use crate::combat::saber::duel::standing::window_ms;
    let rows = [
        ((150u64, 0i32), 150u64),
        ((150, 10), 200),
        ((50, -20), 50),
        ((250, 100), 500),
    ];
    let (right, said) = rule_rows(&rows, |(base, reflex)| window_ms(base, reflex));
    check(
        right,
        format!("advanced: the perfect block window in ms by base and Reflex save, {said}"),
    )
}

/// A critical hit against a block takes twice the Stamina
/// (`block::CRITICAL_TIMES`, applied after the rounding).
fn critical_doubles_the_cost() -> Result<String, String> {
    use crate::combat::saber::duel::exchange::blocked_cost;
    let plain = blocked_cost(10, 500, false);
    let critical = blocked_cost(10, 500, true);
    check(
        critical == 2 * plain,
        format!(
            "advanced: a block of 10 Stamina at an even chance costs {plain}, and {critical} when \
             the swing is a critical hit"
        ),
    )
}

/// A fighter whose Stamina stands above the maximum their level allows is
/// held down to it on the next step, and never shows a bar over the full
/// one. A seat's made-up fighter is level 1, so its maximum is 62.
fn points_clamped_to_cap() -> Result<String, String> {
    use crate::combat::saber::duel::standing;
    let then = "tick 200\nduel 1 points=100\ntick 1";
    let ticks = play(&duel("advanced", "", then))?;
    let blocker = fighters(&ticks, 1);
    let last = meter(blocker.last().ok_or("no ticks")?);
    let want = i32::from(standing::cap(1));
    check(
        last == want,
        format!(
            "advanced: a level 1 fighter set to 100 Stamina stood at {last} after one step; its \
             maximum is {want}"
        ),
    )
}

/// What the Stamina of a player holding block fell by over one fight, and
/// how many blows it parried, with the attacker at `level` levels.
fn drain_from_level(level: u8) -> Result<(i32, usize), String> {
    let more = format!("sheet 0 level={level}");
    let then = "duel 1 points=100\ntick 600 b0=attack h1=block";
    let blocker = fighters(&play(&duel("advanced", &more, then))?, 1);
    Ok((paid(&blocker), count_events(&blocker, Outcome::Parried)))
}

/// The attacker's attack bonus against the blocker's Defense decides what
/// a blocked swing costs: the same blocker loses more Stamina to a level 20
/// attacker than to a level 1 attacker.
fn strong_attacker_drains_more() -> Result<String, String> {
    let (weak, weak_blocks) = drain_from_level(1)?;
    let (strong, strong_blocks) = drain_from_level(20)?;
    check(
        strong > weak,
        format!(
            "advanced: a level 1 attacker took {weak} Stamina over {weak_blocks} parries, a level \
             20 attacker took {strong} over {strong_blocks}"
        ),
    )
}

/// What a vibroblade blocker's Stamina fell by over one fight, and how many
/// blows it parried, holding the melee proficiency feat or not.
fn drain_without_proficiency(proficient: bool) -> Result<(i32, usize), String> {
    let text = format!(
        "scenario probe\nrules advanced\nseed 7\n\
         fighter 0 medium x=0 defence=2 tiers=2 fp=100 hp=400\n\
         fighter 1 vibroblade x=45 yaw=180 defence=2 tiers=2 fp=100 hp=400 proficient={}\n\
         begin\ntick 1 b0=attack b1=attack\ntick 60\n\
         duel 1 points=100\ntick 600 b0=attack h1=block\n",
        u8::from(proficient)
    );
    let blocker = fighters(&play(&text)?, 1);
    Ok((paid(&blocker), count_events(&blocker, Outcome::Parried)))
}

/// A character with no proficiency feat for the weapon in their hand still
/// blocks with it, and counts their Defense `sheet::NOT_PROFICIENT` points
/// lower, so every block costs them more Stamina.
fn unproficient_blocks_at_a_penalty() -> Result<String, String> {
    let (trained, trained_blocks) = drain_without_proficiency(true)?;
    let (untrained, untrained_blocks) = drain_without_proficiency(false)?;
    check(
        untrained_blocks > 0 && untrained > trained,
        format!(
            "advanced: a vibroblade blocker with the melee proficiency feat parried \
             {trained_blocks} blows for {trained} Stamina; one without it parried \
             {untrained_blocks} for {untrained}"
        ),
    )
}

/// A lightsaber user with no Jedi Defense feat blocks a swing: the feat no
/// longer decides whether the block button works.
fn saber_blocks_without_jedi_defense() -> Result<String, String> {
    let text = "scenario probe\nrules advanced\nseed 7\n\
                fighter 0 medium x=0 defence=2 tiers=2 fp=100 hp=400\n\
                fighter 1 medium x=45 yaw=180 defence=0 tiers=2 fp=100 hp=400\n\
                begin\ntick 1 b0=attack b1=attack\ntick 60\n\
                tick 600 b0=attack h1=block\n";
    let (ticks, met) = played(text)?;
    let blocker = fighters(&ticks, 1);
    let parried = count_events(&blocker, Outcome::Parried);
    let stopped = met.iter().filter(|met| met.stopped).count();
    check(
        parried > 0 && stopped > 0,
        format!(
            "advanced: a lightsaber user with no Jedi Defense feat parried {parried} blows and \
             stopped {stopped} of them"
        ),
    )
}

/// A creature parries every swing its block can pay for: the rule that it
/// parried only the swings KOTOR's attack roll would have missed is gone,
/// so an attacker certain to hit (a chance of `margin::MOST`) is still
/// stopped. The creature is level 20, so its maximum Stamina is 100.
fn creature_parry_needs_no_miss_roll() -> Result<String, String> {
    use crate::Seat;
    use crate::combat::Sheet;
    use crate::combat::saber::duel::standing;
    let text = "scenario probe\nrules advanced\nseed 7\n\
                fighter 0 medium x=0 defence=2 tiers=2 fp=100 hp=400\n\
                creature medium x=45 yaw=180 defence=2 tiers=2 fp=100 hp=400\n\
                sheet 0 level=20\nsheet c0 level=20\n\
                begin\ntick 1 b0=attack\ntick 60\ntick 600 b0=attack c0=0\n";
    let (ticks, met) = played(text)?;
    let first = ticks.first().ok_or("no ticks")?;
    let attacker = first
        .own(Seat(0))
        .and_then(|entity| entity.sheet)
        .ok_or("no attacker sheet")?;
    let weapon = attacker.weapons[0].unwrap_or(attacker.main_weapon());
    // A made-up creature's sheet is a commoner's with its feats, so a
    // commoner stands for it here.
    let blocker = Sheet::commoner();
    let chance = standing::block_chance(
        &attacker,
        &weapon,
        &blocker,
        &weapon,
        crate::combat::passive::Game::K1,
    );
    let stopped = met
        .iter()
        .filter(|met| met.stopped && met.guard == Guard::Npc)
        .count();
    let points = ticks
        .iter()
        .filter_map(creature)
        .map(|f| i32::from(f.saber.duel.points))
        .max()
        .unwrap_or(0);
    check(
        stopped > 0 && chance == rules::combat::margin::MOST,
        format!(
            "advanced: the level 20 attacker's chance to hit is {chance} in a thousand; the \
             creature held {points} Stamina and stopped {stopped} of its swings"
        ),
    )
}

/// Under JA the block and kick keys change nothing: the meters stay fresh
/// and seat 1 is harmed as without them.
fn ja_still() -> Result<String, String> {
    let fight = |hold: &str| -> Result<Vec<Fighter>, String> {
        let then = format!("tick 600 b0=attack {hold}");
        Ok(fighters(&play(&duel("ja", "", &then))?, 1))
    };
    let (plain, held) = (fight("")?, fight("h1=block+kick")?);
    let fresh = held
        .iter()
        .all(|f| f.saber.duel == crate::combat::saber::duel::Duel::FRESH);
    let same = plain
        .iter()
        .zip(&held)
        .all(|(a, b)| a.hp == b.hp && a.saber.current_move == b.saber.current_move);
    check(
        fresh && same,
        format!(
            "ja: meters fresh {fresh}; seat 1 the same every tick of {} ({} health at the end)",
            plain.len(),
            plain.last().map_or(0, |f| f.hp)
        ),
    )
}

/// The checks of a kick's Stamina and of a kicked player's guard under the
/// Advanced rules, which the approved test `kick_balance` runs alone.
pub fn kick_probes() -> Checks {
    vec![
        ("kicks_run_dry", kicks_run_dry()),
        ("kicked_player_guards", kicked_player_guards()),
    ]
    .into_iter()
    .chain(KICK_NEEDS.map(|(name, points, kicks)| (name, kick_needs(points, kicks))))
    .collect()
}

pub fn probes() -> Checks {
    vec![
        ("perfect_block", perfect()),
        (
            "perfect_disarms_only_at_zero",
            perfect_disarms_only_at_zero(),
        ),
        ("held_block", held()),
        (
            "blocked_swing_costs_attacker",
            blocked_swing_costs_attacker(),
        ),
        (
            "npc_pays_for_a_blocked_swing",
            npc_pays_for_a_blocked_swing(),
        ),
        ("tired_attacker_staggers", tired_attacker_staggers()),
        ("empty_block_stops_the_blow", empty_block_stops_the_blow()),
        ("same_fight_same_result", same_fight_same_result()),
        ("old_duel_state_loads", old_duel_state_loads()),
        ("swing_charges_creatures", swing_charges_creatures()),
        ("force_does_not_stop_a_block", force_does_not_stop_a_block()),
        ("tired_swings_are_slow", tired_swings_are_slow()),
        ("meters_refill", refill()),
        ("creature_blocks", creature_blocks()),
        ("bolts_need_block", bolts()),
        ("vibroblade_blocks", vibroblade_blocks()),
        ("put_away_saber_blocks", put_away_blocks("medium")),
        ("put_away_vibroblade_blocks", put_away_blocks("vibroblade")),
        ("led_companion_blocks", led_companion_blocks()),
        ("led_companion_keeps_style", led_companion_keeps_style()),
        ("kick_floors", kicked()),
        ("split_kick_slowed", split_kick_slowed()),
        (
            "unarmed_kick_adds_strength_and_feat",
            unarmed_kick_adds_strength_and_feat(),
        ),
        ("bare_quick_kick_staggers", bare_quick_kick_staggers()),
        ("bare_charged_kick_floors", bare_charged_kick_floors()),
        ("split_kick_posed_slowed", split_kick_posed_slowed()),
        ("split_kick_no_punch_blow", split_kick_no_punch_blow()),
        ("spin_kick_one_punch_blow", spin_kick_one_punch_blow()),
        ("punches_chain_on_clicks", punches_chain_on_clicks()),
        ("click_during_punch_kept", click_during_punch_kept()),
        ("chained_damage_per_round", chained_damage_per_round()),
        ("spin_kick_turns_all_around", spin_kick_turns_all_around()),
        ("next_punch_waits_for_kick", next_punch_waits_for_kick()),
        ("staff_breaks", staff_breaks()),
        ("player_staff_holds", player_staff_holds()),
        ("running_block", runs_blocking()),
        ("locks_advanced", locks("advanced")),
        ("cap_by_level", cap_by_level()),
        ("refill_by_constitution", refill_by_constitution()),
        ("window_by_reflex", window_by_reflex()),
        ("critical_doubles_the_cost", critical_doubles_the_cost()),
        ("points_clamped_to_cap", points_clamped_to_cap()),
        ("strong_attacker_drains_more", strong_attacker_drains_more()),
        (
            "unproficient_blocks_at_a_penalty",
            unproficient_blocks_at_a_penalty(),
        ),
        (
            "saber_blocks_without_jedi_defense",
            saber_blocks_without_jedi_defense(),
        ),
        (
            "creature_parry_needs_no_miss_roll",
            creature_parry_needs_no_miss_roll(),
        ),
        ("arc_by_tier", arc_by_tier()),
        ("bolt_price_by_tier", bolt_price_by_tier()),
        ("wild_deflection_is_free", wild_deflection_is_free()),
        ("no_feat_no_deflection", no_feat_no_deflection()),
        ("vibroblade_never_deflects", vibroblade_never_deflects()),
        ("bolt_from_behind_hits", bolt_from_behind_hits()),
        ("creature_side_shot", creature_side_shot()),
        ("player_side_shot", player_side_shot()),
        ("unknown_shooter_way", unknown_shooter_way()),
        ("ja_unchanged", ja_still()),
        ("npc_kick_rolls", npc_kick_rolls()),
        ("guarding_npc_kicked", guarding_npc_kicked()),
        ("npc_kick_guards", npc_kick_guards()),
        (
            "npc_heavy_parry_drains_and_holds_refill",
            super::duelling_probes::stamina::npc_heavy_parry_drains_and_holds_refill(),
        ),
    ]
    .into_iter()
    .chain(kick_probes())
    .chain(KICK_USES.map(|(name, x, unlit)| (name, kick_uses(x, unlit))))
    .chain(
        SPIN_PRESSES
            .map(|(name, rules, kind, press, spins)| (name, spin_press(rules, kind, press, spins))),
    )
    .chain(SIDE_KICKS.map(|(name, kicker, sides, want)| (name, side_kick(kicker, sides, want))))
    .chain(KICK_STARTS.map(|(name, current, next, uses)| (name, kick_start(current, next, uses))))
    .chain(KEY_MOVES.map(|(name, fighter, keys, want)| (name, key_moves(fighter, keys, want))))
    .chain(
        DOWN_KEYS
            .map(|(name, points, keys, roll, force)| (name, gets_up(points, keys, roll, force))),
    )
    .collect()
}

/// In-world probes for the saber combat overhaul (2026-12):
/// - NPC attacked from behind never gets a lucky back-parry (`duel.block.fallback = 0`).
/// - A fresh attacking NPC never auto-parries body hits mid-swing (`Man::guards`).
/// - JA physical blade-on-blade intersections clash deterministically even at 95% hit chance.
pub fn overhaul_probes() -> Checks {
    let backstab = || -> Result<String, String> {
        let text = "scenario probe\nrules advanced\nseed 7\n\
                    fighter 0 medium x=-45 yaw=0 defence=2 tiers=2 fp=100 hp=40000\n\
                    creature medium x=0 yaw=0 defence=2 tiers=2 hp=40000\n\
                    begin\ntick 1 b0=attack\ntick 60\n\
                    duel c0 tier=boss rest=9000\n\
                    tick 240 b0=attack c0=0\n";
        let (ticks, met) = played(text)?;
        let back_parries = met
            .iter()
            .filter(|e| e.guard == Guard::Npc && e.stopped)
            .count();
        check(
            !ticks.is_empty() && back_parries == 0,
            format!("back-parries={back_parries} over {} ticks", ticks.len()),
        )
    };
    let mid_swing = || -> Result<String, String> {
        let text = "scenario probe\nrules advanced\nseed 7\n\
                    fighter 0 medium x=0 defence=2 tiers=2 fp=100 hp=40000\n\
                    creature medium x=45 yaw=180 defence=2 tiers=2 hp=40000\n\
                    begin\ntick 1 b0=attack\ntick 60\nduel c0 points=90\n\
                    tick 200 b0=attack\n";
        tap::listen();
        let res = play(text);
        let tapped = tap::take();
        tap::stop();
        let ticks = res?;
        let fresh_mid_swing_body_parry = tapped.iter().any(|e| {
            if let Tapped::Exchange {
                tick,
                guard: Guard::Npc,
                stopped: true,
                met: false,
                ..
            } = *e
            {
                ticks
                    .iter()
                    .find(|fr| fr.tick == tick)
                    .and_then(creature)
                    .is_some_and(|f| {
                        let mv = f.saber.current_move;
                        mv.attack() || mv.in_between() || mv.bounce() || mv.knockaway()
                    })
            } else {
                false
            }
        });
        check(
            !fresh_mid_swing_body_parry,
            format!(
                "fresh mid-swing body parry={fresh_mid_swing_body_parry} across {} tapped events",
                tapped.len()
            ),
        )
    };
    let ja_clash = || -> Result<String, String> {
        let text = "scenario probe\nrules ja\nseed 7\n\
                    fighter 0 medium x=0 defence=2 tiers=2 fp=100 hp=40000\n\
                    fighter 1 medium x=45 yaw=180 defence=2 tiers=2 fp=100 hp=40000\n\
                    sheet 0 level=20\nsheet 1 level=1\n\
                    begin\ntick 1 b0=attack b1=attack\ntick 60\n\
                    tick 20 b0=attack\ntick 600 b0=attack b1=attack\n";
        tap::listen();
        let res = play(text);
        let tapped = tap::take();
        tap::stop();
        let ticks = res?;
        let clashes = tapped
            .iter()
            .filter(|e| matches!(e, Tapped::Clash { .. }))
            .count();
        check(
            !ticks.is_empty() && clashes > 0,
            format!("JA blade-on-blade clashes at 95% hit chance: {clashes}"),
        )
    };
    vec![
        ("no_npc_lucky_back_parry", backstab()),
        ("fresh_npc_drops_body_guard_mid_swing", mid_swing()),
        ("ja_blade_clash_deterministic", ja_clash()),
    ]
}
