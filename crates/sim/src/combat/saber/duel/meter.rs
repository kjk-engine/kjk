//! The Advanced rules' one bar (`docs/SABER-RULES.md` 1, 9.1): what a
//! fighter pays from (block points, which a player reads as Stamina),
//! what a move costs, what fighting well gives back, the refill, and a
//! hilt's wear.

use super::Duel;
use super::standing;
use crate::combat::Fighter;
use crate::combat::saber::{Move, Style};

/// The Force left, in points (1% of the pool each).
pub fn force(f: &Fighter, pool: u16) -> i32 {
    (f.fp / i32::from(pool.max(1))).max(0)
}

/// What the meter holds: the block points.
pub fn meter(f: &Fighter) -> i32 {
    i32::from(f.saber.duel.points)
}

/// Block points moved by `points` (either way), within the bar: never
/// below 0 and never above `cap`, the most the holder's level allows
/// (`standing::cap`). A bar already over the cap, because the holder's
/// level fell or the save was made before the cap existed, is brought down
/// to it here.
pub fn shift_points(duel: &mut Duel, points: i32, cap: u8) {
    duel.points = (i32::from(duel.points) + points).clamp(0, i32::from(cap)) as u8;
}

/// `points` paid from a bar whose maximum is `cap`.
pub fn spend(f: &mut Fighter, points: i32, cap: u8) {
    if points <= 0 {
        return;
    }
    shift_points(&mut f.saber.duel, -points, cap);
}

/// `points` gained into a bar whose maximum is `cap`.
pub fn earn(f: &mut Fighter, points: i32, cap: u8) {
    shift_points(&mut f.saber.duel, points.max(0), cap);
}

/// A bar whose maximum is `cap` moved by `points`: paid when negative,
/// gained when positive.
pub fn change(f: &mut Fighter, points: i32, cap: u8) {
    if points < 0 {
        spend(f, -points, cap);
    } else {
        earn(f, points, cap);
    }
}

/// A swing begun (`next`, after `current`) and what it costs its fighter
/// (`docs/SABER-RULES.md` 1.2): `costs::SWING` block points, from a player
/// and a creature alike. A kick begun with a lit blade takes
/// `kicks::USES` block points instead (`kicked`). A kick that follows
/// another kick move is part of the same kick and takes nothing more.
pub fn started(f: &mut Fighter, current: Move, next: Move, cap: u8) {
    started_with_rules(f, current, next, cap, &rules::DEFAULTS);
}

/// [`started`] reading a live [`rules::RuleBook`].
pub fn started_with_rules(
    f: &mut Fighter,
    current: Move,
    next: Move,
    cap: u8,
    book: &rules::RuleBook,
) {
    if next == current {
        return;
    }
    if next.pure_attack() {
        spend(f, book.duel.costs.swing, cap);
    } else if charged_kick(next) && !charged_kick(current) {
        kicked_with_rules(f, cap, book);
    }
}

/// Whether beginning `mv` is a kick that takes `kicks::USES` block points
/// (`docs/SABER-RULES.md` 9.2). These are the four kicks, the three special
/// kicks and the four air kicks. A bash with the hilt is not a kick here.
pub fn charged_kick(mv: Move) -> bool {
    mv.kick() && mv != Move::HILT_BASH
}

/// Whether a fighter with `points` block points may start a kick under the
/// Advanced rules (`docs/SABER-RULES.md` 9.2). It needs at least
/// `kicks::USES` points. With fewer, the kick does not start and nothing is
/// taken.
pub fn can_kick(points: i32) -> bool {
    can_kick_with_rules(points, &rules::DEFAULTS)
}

/// [`can_kick`] reading a live [`rules::RuleBook`].
pub fn can_kick_with_rules(points: i32, book: &rules::RuleBook) -> bool {
    points >= book.duel.kicks.uses
}

/// The Stamina a bare-handed kick uses under the Advanced rules:
/// `duel::kicks::BARE_USES` for a quick, charged or air kick, or
/// `duel::kicks::SPECIAL_USES` for the `special` spin and split kicks.
pub fn bare_kick_uses(special: bool, book: &rules::RuleBook) -> i32 {
    match special {
        true => book.duel.kicks.special_uses,
        false => book.duel.kicks.bare_uses,
    }
}

/// Whether a character with `points` Stamina may start a bare-handed kick
/// (`bare_kick_uses`).
pub fn can_bare_kick_with_rules(points: i32, special: bool, book: &rules::RuleBook) -> bool {
    points >= bare_kick_uses(special, book)
}

/// A bare-handed kick begun under the Advanced rules: the kicker loses
/// `bare_kick_uses` Stamina, whether or not the kick hits.
pub fn bare_kicked_with_rules(f: &mut Fighter, special: bool, cap: u8, book: &rules::RuleBook) {
    spend(f, bare_kick_uses(special, book), cap);
}

/// A bare-handed punch begun under the Advanced rules (`costs.punch` indexed
/// by style: 0 fast, 1 medium, 2 strong).
pub fn punched_with_rules(f: &mut Fighter, style: usize, cap: u8, book: &rules::RuleBook) {
    let cost = book.duel.costs.punch[style.min(2)];
    spend(f, cost, cap);
}

/// Whether a character with `points` Stamina may grab
/// (`rules::duel::grab::MISS_USES`).
pub fn can_grab(points: i32) -> bool {
    can_grab_with_rules(points, &rules::DEFAULTS)
}

/// [`can_grab`] reading a live [`rules::RuleBook`].
pub fn can_grab_with_rules(points: i32, book: &rules::RuleBook) -> bool {
    points >= book.duel.grab.miss_uses
}

/// A grab begun with bare hands (`motion::Move::duel_grab`): the grabber
/// loses `grab::MISS_USES` Stamina on the attempt.
pub fn grabbed(f: &mut Fighter, cap: u8) {
    grabbed_with_rules(f, cap, &rules::DEFAULTS);
}

/// [`grabbed`] reading a live [`rules::RuleBook`].
pub fn grabbed_with_rules(f: &mut Fighter, cap: u8, book: &rules::RuleBook) {
    spend(f, book.duel.grab.miss_uses, cap);
}

/// A bare-handed grab that held: the grabber loses `grab::HOLD_USES` more
/// Stamina (down to 0).
pub fn grab_held_with_rules(f: &mut Fighter, cap: u8, book: &rules::RuleBook) {
    spend(f, book.duel.grab.hold_uses, cap);
}

/// A kick begun under the Advanced rules (`docs/SABER-RULES.md` 9.2). The
/// kicker loses `kicks::USES` block points, whether or not the kick hits.
/// The bar does not go below 0.
pub fn kicked(f: &mut Fighter, cap: u8) {
    kicked_with_rules(f, cap, &rules::DEFAULTS);
}

/// [`kicked`] reading a live [`rules::RuleBook`].
pub fn kicked_with_rules(f: &mut Fighter, cap: u8, book: &rules::RuleBook) {
    spend(f, book.duel.kicks.uses, cap);
}

/// What a creature's own block move costs it (`docs/SABER-RULES.md` 1.2):
/// `costs::PAIR_KNOCKAWAY` for a knockaway with two blades,
/// `costs::PARRY` for a parry or a one-blade knockaway. A player pays
/// nothing for these, because the exchange already charged the block.
pub fn creature_blocked(f: &mut Fighter, style: Option<Style>, current: Move, next: Move, cap: u8) {
    creature_blocked_with_rules(f, style, current, next, cap, &rules::DEFAULTS);
}

/// [`creature_blocked`] reading a live [`rules::RuleBook`].
pub fn creature_blocked_with_rules(
    f: &mut Fighter,
    style: Option<Style>,
    current: Move,
    next: Move,
    cap: u8,
    book: &rules::RuleBook,
) {
    if next == current {
        return;
    }
    let two_blades = matches!(style, Some(Style::Dual | Style::Staff));
    if next.knockaway() && two_blades {
        spend(f, book.duel.costs.pair_knockaway, cap);
    } else if next.knockaway() || next.parry() {
        spend(f, book.duel.costs.parry, cap);
    }
}

/// How a fighter moves while its block points come back
/// (`refill::BY_STANCE`, in the order of that table).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Stance {
    #[default]
    Standing,
    Walking,
    Running,
}

impl Stance {
    /// How `ps` moves: running by its legs' animation, walking by its
    /// speed along the floor, else standing. A crouched fighter is walking
    /// or standing by the same speed.
    pub fn of(ps: &crate::motion::MotionState) -> Stance {
        Self::of_with_rules(ps, &rules::DEFAULTS)
    }

    /// [`Stance::of`] reading a live [`rules::RuleBook`].
    pub fn of_with_rules(ps: &crate::motion::MotionState, book: &rules::RuleBook) -> Stance {
        let [x, y, _] = ps.velocity;
        let walking_above = book.duel.refill.walking_above;
        if crate::motion::anim::is_run(ps.legs.anim) {
            Stance::Running
        } else if x * x + y * y > walking_above * walking_above {
            Stance::Walking
        } else {
            Stance::Standing
        }
    }

    /// How fast its block points come back, in percent of the standing
    /// rate (`refill::BY_STANCE`).
    pub fn percent(self) -> u64 {
        self.percent_with_rules(&rules::DEFAULTS)
    }

    /// [`Stance::percent`] reading a live [`rules::RuleBook`].
    pub fn percent_with_rules(self, book: &rules::RuleBook) -> u64 {
        u64::from(book.duel.refill.by_stance[self as usize])
    }
}

/// What the refill reads of a saber user (`refill`).
#[derive(Debug, Clone, Copy, Default)]
pub struct Rest {
    pub player: bool,
    /// The most block points its level lets it hold (`standing::cap`).
    pub cap: u8,
    /// Its Constitution modifier: how long it waits for block points to
    /// come back (`standing::refill_wait`).
    pub constitution: i32,
    pub on_ground: bool,
    pub stance: Stance,
    pub floored: bool,
    pub locked: bool,
    /// Swinging, in a special, a parry, a return, a stab, a bounce or a
    /// broken move.
    pub busy: bool,
    /// Its saber away from its hand.
    pub thrown: bool,
    /// Staggered or knocked aside, or just after a block.
    pub shaken: bool,
    /// In a rage's recovery.
    pub recovering: bool,
    /// An NPC that turned a bolt lately (`defence::bolts_turned_lately`).
    pub under_fire: bool,
}

/// One step of a fighter's Stamina bar at `now` (`docs/SABER-RULES.md` 1.3,
/// 9.1): the block points' refill and a hilt mending. Not in a scene
/// (`scene`). Every step holds the bar within what the fighter's level
/// allows, so one that stands over its maximum is brought down to it.
pub fn refill(f: &mut Fighter, rest: Rest, now: u64) {
    refill_with_rules(f, rest, now, &rules::DEFAULTS);
}

/// [`refill`] reading a live [`rules::RuleBook`].
pub fn refill_with_rules(f: &mut Fighter, rest: Rest, now: u64, book: &rules::RuleBook) {
    f.saber.duel.scened = false;
    shift_points(&mut f.saber.duel, 0, rest.cap);
    points_with_rules(f, rest, now, book);
    mend_with_rules(&mut f.saber.duel, now, book);
}

/// A step of a fighter in a scene, which plays by KOTOR's rules under every
/// saber mode (`world::scene::Held::saber_rules`): its bar stands still,
/// and a player's is filled as the scene starts, as Movie Duels sets it at
/// a cutscene's start (`docs/SABER-RULES.md` 1.3). Its Force is KOTOR's and
/// is left as it is: a conversation refills no one's. The scene's start
/// also ends the fighter's block and closes its perfect block window,
/// because no command of the player moves the body during the scene.
pub fn scene(f: &mut Fighter, player: bool, cap: u8) {
    let duel = &mut f.saber.duel;
    if player && !duel.scened {
        duel.points = cap;
    }
    if !duel.scened {
        duel.block_held = false;
        duel.aimed = false;
        duel.perfect_until = 0;
    }
    duel.scened = true;
    duel.warn = false;
}

/// The block points' refill (`docs/SABER-RULES.md` 1.3), the same for a
/// player and a creature: `refill::GAIN` points every `refill::TICK_MS`
/// scaled by how the fighter moves (`Stance::percent`: less walking, still
/// less running) and slowed for an NPC under fire (`refill::UNDER_FIRE`),
/// unless it is spending them: swinging, shaken, down, off the ground or,
/// for a player, holding block. A thrown saber, or a rage's
/// recovery, makes each wait longer.
/// Every wait is shortened or lengthened by the fighter's Constitution
/// modifier (`wait_of`). The next point is due one wait after the last was
/// due, so that a wait shorter than a step is kept on average.
fn points_with_rules(f: &mut Fighter, rest: Rest, now: u64, book: &rules::RuleBook) {
    let r = &book.duel.refill;
    let duel = &mut f.saber.duel;
    let mut percent = rest.stance.percent_with_rules(book);
    if rest.under_fire {
        percent = percent * u64::from(r.under_fire) / 100;
    }
    let spending = rest.busy
        || rest.shaken
        || rest.floored
        || !rest.on_ground
        || (rest.player && duel.block_held);
    if now < duel.refill_at || percent == 0 || spending {
        return;
    }
    shift_points(duel, r.gain, rest.cap);
    let mut wait = r.tick_ms * 100 / percent;
    if rest.thrown {
        wait += r.slow_ms;
    } else if rest.recovering {
        wait += r.tick_ms;
    }
    let wait = wait_of(wait, rest.constitution, book).max(1);
    let kept = duel.refill_at + wait;
    duel.refill_at = if kept > now { kept } else { now + wait };
}

/// A refill wait of `wait_ms` as a fighter whose Constitution modifier is
/// `constitution` waits it (`standing::refill_wait_with_rules`, thousandths).
fn wait_of(wait_ms: u64, constitution: i32, book: &rules::RuleBook) -> u64 {
    wait_ms * standing::refill_wait_with_rules(constitution, book) as u64 / 1000
}

/// A hilt mending (`wear::MEND_MS`), never back to cracked's mark once
/// past it.
fn mend_with_rules(duel: &mut Duel, now: u64, book: &rules::RuleBook) {
    let w = &book.duel.wear;
    let [after, every] = w.mend_ms;
    if duel.wear == 0 || duel.broken || now < duel.wear_at + after {
        return;
    }
    let floor = if duel.wear > w.levels[0] {
        w.levels[0] + 1
    } else {
        0
    };
    duel.wear = duel.wear.saturating_sub(1).max(floor);
    duel.wear_at = now + every - after;
}

/// What a blow on another gives its striker (`docs/SABER-RULES.md` 1.3): a
/// kill `gains::KILL` (`gains::KILL_BLOCKING` to a player holding block);
/// a player's hit at the easier difficulties `gains::HURT` or a killing
/// one `gains::HURT_LETHAL` (`gains::HURT_BLOCKING` holding block).
pub fn rewarded(f: &mut Fighter, player: bool, killed: bool, cap: u8) {
    rewarded_with_rules(f, player, killed, cap, &rules::DEFAULTS);
}

/// [`rewarded`] reading a live [`rules::RuleBook`].
pub fn rewarded_with_rules(
    f: &mut Fighter,
    player: bool,
    killed: bool,
    cap: u8,
    book: &rules::RuleBook,
) {
    let g = &book.duel.gains;
    let blocking = player && f.saber.duel.block_held;
    let mut gain = 0;
    if killed {
        gain += if blocking { g.kill_blocking } else { g.kill };
    }
    if player && book.duel.difficulty.level <= g.hurt_easiest {
        gain += match (blocking, killed) {
            (true, _) => g.hurt_blocking,
            (false, true) => g.hurt_lethal,
            (false, false) => g.hurt,
        };
    }
    earn(f, gain, cap);
}

/// Whose hilts wear (`wear::WHO`): nobody's, creatures', everyone's.
pub fn wears(player: bool) -> bool {
    wears_with_rules(player, &rules::DEFAULTS)
}

/// [`wears`] reading a live [`rules::RuleBook`].
pub fn wears_with_rules(player: bool, book: &rules::RuleBook) -> bool {
    match book.duel.wear.who {
        0 => false,
        1 => !player,
        _ => true,
    }
}

/// What a blocked blow wears a hilt (`docs/SABER-RULES.md` 9.1): by the
/// attacker's style or move, more from a raging attacker and on a spent
/// blocker; rounded up.
pub fn wear_of(style: Style, special: bool, raging: bool, blocker_points: i32) -> u16 {
    wear_of_with_rules(style, special, raging, blocker_points, &rules::DEFAULTS)
}

/// [`wear_of`] reading a live [`rules::RuleBook`].
pub fn wear_of_with_rules(
    style: Style,
    special: bool,
    raging: bool,
    blocker_points: i32,
    book: &rules::RuleBook,
) -> u16 {
    let w = &book.duel.wear;
    let [heavy, medium, other] = w.gains;
    let base = match style {
        _ if special || super::heavy_wear(style) => heavy,
        Style::Medium => medium,
        Style::Fast
        | Style::Dual
        | Style::Staff
        | Style::Strong
        | Style::Desann
        | Style::Tavion => other,
    };
    let mut worn = f32::from(base);
    if raging {
        worn *= w.times[0];
    }
    if blocker_points <= w.low {
        worn *= w.times[1];
    }
    worn.ceil() as u16
}

/// A hilt worn by `worn` at `now`; whether it is worn through
/// (`wear::LEVELS`).
pub fn wear(duel: &mut Duel, worn: u16, now: u64) -> bool {
    wear_with_rules(duel, worn, now, &rules::DEFAULTS)
}

/// [`wear`] reading a live [`rules::RuleBook`].
pub fn wear_with_rules(duel: &mut Duel, worn: u16, now: u64, book: &rules::RuleBook) -> bool {
    duel.wear = duel.wear.saturating_add(worn);
    duel.wear_at = now;
    duel.wear >= book.duel.wear.levels[1]
}
