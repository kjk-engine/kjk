//! Advanced duel state (`Duel`, `DuelGuard`, `AimSide`, `Turn`).

use sim_core::wire::Writer;

use crate::combat::damage;
use crate::combat::fighter::Fighter;
use crate::combat::forms;
use crate::combat::passive::Game;
use crate::combat::sheet::{Sheet, Weapon, feats};
use crate::math::{self, Vec3};
use crate::motion::MotionState;
use crate::saber::{DuelPace, Move, Quad, Style};

/// A fighter's last hit point (hundredths): at it a saber user blocks no more.
pub const LAST_HEALTH: i32 = 100;
/// The block cost factor in thousandths that leaves a block's cost unchanged.
pub const PLAIN_BLOCK_COST: u32 = 1000;

/// How many flags a duel's encoding packs.
pub const FLAGS: usize = 8;
/// How many times a duel's encoding holds.
pub const TIMES: usize = 11;
/// What a duel's encoding writes for no late swing (`Duel::late_swing`).
pub const NO_SWING: u16 = u16::MAX;

/// How a blocker blocks, in the order the decision tests them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DuelGuard {
    Perfect,
    Active,
    Held,
    Npc,
    None,
}

/// What a side plays after a duel exchange.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DuelTook {
    #[default]
    Nothing,
    /// Its swing bounces off, at the listed pace.
    Bounce(DuelPace),
    /// An attack bounce from the active style group.
    AttackBounce,
    /// A heavy stagger on an attacker.
    HeavyStagger,
    /// A stagger on a blocker or on an empty block against a plain swing.
    Stagger,
    /// Knocked to the ground on an empty block against a heavy swing.
    KnockedDown,
    /// A knockaway parry where the blow came in.
    Knockaway,
    /// A knockaway of a tired fighter.
    KnockedAside,
    /// A parry where the blow came in.
    Parry,
    /// A weary parry when the blocker is spent or the blow is heavy.
    WearyParry,
    /// The saber knocked out of the hand.
    Disarm,
}

/// A saber's duel meters and timers (`SaberState::duel`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Duel {
    pub points: u8,
    pub block_held: bool,
    pub aimed: bool,
    pub fake: bool,
    pub stance: bool,
    pub scened: bool,
    pub warn: bool,
    pub broken: bool,
    pub perfect_until: u64,
    pub perfect_at: u64,
    pub riposte_until: u64,
    pub refill_at: u64,
    pub guard_until: u64,
    pub aimed_at: u64,
    pub meditate_at: u64,
    pub wear_at: u64,
    pub pace: DuelPace,
    pub wear: u16,
    pub parry: u8,
    pub parry_at: u64,
    pub parry_until: u64,
    pub windup_until: u64,
    pub charging: bool,
    pub swing_began: u64,
    pub late_swing: Option<Move>,
}

impl Duel {
    pub const FRESH: Duel = Duel {
        points: ::rules::duel::meters::POINTS_MAX,
        block_held: false,
        aimed: false,
        fake: false,
        stance: false,
        scened: false,
        warn: false,
        broken: false,
        perfect_until: 0,
        perfect_at: 0,
        riposte_until: 0,
        refill_at: 0,
        guard_until: 0,
        aimed_at: 0,
        meditate_at: 0,
        wear_at: 0,
        pace: DuelPace::Own,
        wear: 0,
        parry: 0,
        parry_at: 0,
        parry_until: 0,
        windup_until: 0,
        charging: false,
        swing_began: 0,
        late_swing: None,
    };

    pub fn flags(&self) -> [bool; FLAGS] {
        [
            self.block_held,
            self.warn,
            self.broken,
            self.aimed,
            self.fake,
            false,
            self.stance,
            self.scened,
        ]
    }

    pub fn times(&self) -> [u64; TIMES] {
        [
            self.perfect_until,
            self.perfect_at,
            self.riposte_until,
            self.refill_at,
            self.guard_until,
            self.aimed_at,
            self.meditate_at,
            self.wear_at,
            0,
            self.parry_at,
            self.parry_until,
        ]
    }

    pub fn encode(&self, out: &mut Writer) {
        out.u8(self.points);
        let bits = (self.flags().iter().enumerate())
            .fold(0u16, |bits, (i, &on)| bits | u16::from(on) << i);
        out.u16(bits);
        for time in self.times() {
            out.u64(time);
        }
        out.u8(self.pace as u8);
        out.u16(self.wear);
        out.u8(self.parry);
        out.u64(self.windup_until);
        out.u8(u8::from(self.charging));
        out.u64(self.swing_began);
        out.u16(self.late_swing.map_or(NO_SWING, Move::index));
    }

    #[inline]
    pub fn guard(&self, now: u64) -> DuelGuard {
        match (self.block_held, self.aimed) {
            (false, _) => DuelGuard::None,
            (true, _) if now < self.perfect_until => DuelGuard::Perfect,
            (true, true) => DuelGuard::Active,
            (true, false) => DuelGuard::Held,
        }
    }

    #[inline]
    pub fn tired(&self) -> bool {
        i32::from(self.points) <= ::rules::duel::meters::TIRED
    }
}

impl Default for Duel {
    fn default() -> Duel {
        Duel::FRESH
    }
}

/// The side a swing comes from, or the side a camera turn points toward.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AimSide {
    Left,
    Right,
    Above,
}

#[inline]
pub fn aim_side(deg: f32) -> Option<AimSide> {
    match deg {
        deg if (45.0..135.0).contains(&deg) => Some(AimSide::Right),
        deg if deg > 225.0 && deg <= 315.0 => Some(AimSide::Left),
        deg if (135.0..=225.0).contains(&deg) => None,
        _ => Some(AimSide::Above),
    }
}

/// How long one part of the camera turn lasts (ms).
pub const PART_MS: u64 = 1000 / ::rules::engine::tick::HZ as u64;
/// How many parts of the camera turn a body keeps.
pub const PARTS: usize = ::rules::duel::targeted::TURN_MS.div_ceil(PART_MS) as usize;
const _: () = assert!(PARTS > 0, "the camera turn's time holds at least one part");

/// The camera turns of a body the player controls while holding the block button.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Turn {
    pub aim: Option<f32>,
    pub parts: [[i32; 2]; PARTS],
    pub part: u64,
    pub keyed: bool,
    pub held: bool,
}

impl Default for Turn {
    fn default() -> Self {
        Turn::NONE
    }
}

impl Turn {
    pub const NONE: Turn = Turn {
        aim: None,
        parts: [[0; 2]; PARTS],
        part: 0,
        keyed: false,
        held: false,
    };

    pub const KEYED: Turn = Turn {
        keyed: true,
        ..Turn::NONE
    };

    pub const HELD: Turn = Turn {
        held: true,
        ..Turn::KEYED
    };

    pub fn step(&mut self, now: u64, from: [i16; 3], to: [i16; 3]) {
        self.step_with_rules(now, from, to, &::rules::DEFAULTS);
    }

    pub fn step_with_rules(
        &mut self,
        now: u64,
        from: [i16; 3],
        to: [i16; 3],
        book: &::rules::RuleBook,
    ) {
        let part = now / PART_MS;
        let gone = part
            .checked_sub(self.part)
            .map_or(PARTS as u64, |gone| gone.min(PARTS as u64));
        for each in 1..=gone {
            self.parts[((self.part + each) % PARTS as u64) as usize] = [0; 2];
        }
        self.part = part;
        let changed = |axis: usize| i32::from(to[axis].wrapping_sub(from[axis]));
        let slot = &mut self.parts[(part % PARTS as u64) as usize];
        *slot = [slot[0] - changed(1), slot[1] - changed(0)];
        let [right, up] = (self.parts.iter()).fold([0i64; 2], |[right, up], [r, u]| {
            [right + i64::from(*r), up + i64::from(*u)]
        });
        let least = f64::from(book.duel.targeted.turn_deg) * 65_536.0 / 360.0;
        if (right * right + up * up) as f64 > least * least {
            let deg = math::atan2_deg(right as f32, up as f32);
            self.aim = Some(if deg < 0.0 {
                (deg + 360.0) % 360.0
            } else {
                deg
            });
        }
    }

    #[inline]
    pub fn side(&self) -> Option<AimSide> {
        self.aim.and_then(aim_side)
    }

    pub fn encode(&self, out: &mut Writer) {
        for (tag, blank) in [(0, Turn::NONE), (2, Turn::KEYED)] {
            if *self == blank {
                out.u8(tag);
                return;
            }
        }
        out.u8(1);
        out.u8(u8::from(self.aim.is_some()));
        out.f32(self.aim.unwrap_or(0.0));
        out.u64(self.part);
        for [right, up] in self.parts {
            out.u32(right as u32);
            out.u32(up as u32);
        }
    }
}

/// Returns true when `mv` is only stopped by a perfect block.
#[inline]
pub fn unblockable(mv: Move) -> bool {
    use Move::*;
    mv.kata()
        || matches!(
            mv,
            A_BACK
                | A_BACKSTAB
                | A_BACK_CR
                | A_BACKFLIP_ATK
                | BUTTERFLY_LEFT
                | BUTTERFLY_RIGHT
                | JUMPATTACK_STAFF_LEFT
                | JUMPATTACK_STAFF_RIGHT
                | JUMPATTACK_DUAL
                | A_JUMP_T__B_
                | A_FLIP_STAB
                | A_FLIP_SLASH
                | SPINATTACK
                | SPINATTACK_DUAL
                | SPINATTACK_ALORA
                | LEAP_ATTACK
                | STABDOWN
                | STABDOWN_STAFF
                | STABDOWN_DUAL
                | PULL_ATTACK_STAB
                | PULL_ATTACK_SWING
                | DUAL_FB
                | DUAL_LR
        )
}

/// Returns true when `from` lies in front of an actor at `origin` facing `yaw`.
#[inline]
pub fn in_front(origin: Vec3, yaw: f32, from: Vec3) -> bool {
    in_front_with_rules(origin, yaw, from, &::rules::DEFAULTS)
}

/// [`in_front`] reading a live [`rules::RuleBook`].
#[inline]
pub fn in_front_with_rules(origin: Vec3, yaw: f32, from: Vec3, book: &::rules::RuleBook) -> bool {
    let (forward, _, _) = math::angle_vectors([0.0, yaw, 0.0]);
    let mut way = math::sub(from, origin);
    way[2] = 0.0;
    math::normalize(&mut way);
    math::dot(way, forward) > book.duel.block.cone
}

/// Returns the base perfect block window in milliseconds for the active difficulty.
#[inline]
pub fn window() -> u64 {
    window_with_rules(&::rules::DEFAULTS)
}

/// [`window`] reading a live [`rules::RuleBook`].
#[inline]
pub fn window_with_rules(book: &::rules::RuleBook) -> u64 {
    let w = &book.duel.perfect.window_ms;
    w[book.duel.difficulty.level.min(w.len() - 1)]
}

/// What holding the block button requires of a fighter in the weapon step.
#[derive(Debug, Clone, Copy)]
pub struct Hold {
    pub blade: bool,
    pub meter: i32,
    pub on_ground: bool,
    pub busy: bool,
}

/// Returns true when a held block button is active under default rules.
#[inline]
pub fn can_hold(hold: &Hold) -> bool {
    can_hold_with_rules(hold, &::rules::DEFAULTS)
}

/// [`can_hold`] reading a live [`rules::RuleBook`].
#[inline]
pub fn can_hold_with_rules(hold: &Hold, book: &::rules::RuleBook) -> bool {
    hold.blade && hold.meter >= book.duel.meters.least && hold.on_ground && !hold.busy
}

/// Returns true when a block remains active while running under default rules.
#[inline]
pub fn runs_blocking(meter: i32) -> bool {
    runs_blocking_with_rules(meter, &::rules::DEFAULTS)
}

/// [`runs_blocking`] reading a live [`rules::RuleBook`].
#[inline]
pub fn runs_blocking_with_rules(meter: i32, book: &::rules::RuleBook) -> bool {
    meter >= book.duel.meters.run_least
}

/// Returns the duel swing speed multiplier for `style` under default rules.
#[inline]
pub fn swing_speed(style: Option<Style>) -> f32 {
    swing_speed_with_rules(style, &::rules::DEFAULTS)
}

/// [`swing_speed`] reading a live [`rules::RuleBook`].
#[inline]
pub fn swing_speed_with_rules(style: Option<Style>, book: &::rules::RuleBook) -> f32 {
    let s = &book.duel.speed.styles;
    match style {
        Some(style) => s[style.spec().duel_speed_idx],
        None => s[1],
    }
}

/// Returns the Advanced-rules playback speed multiplier for `next`.
#[inline]
pub fn play_speed(duel: &Duel, style: Option<Style>, next: Move, now: u64) -> f32 {
    play_speed_with_rules(duel, style, next, now, &::rules::DEFAULTS)
}

/// [`play_speed`] reading a live [`rules::RuleBook`].
#[inline]
pub fn play_speed_with_rules(
    duel: &Duel,
    style: Option<Style>,
    next: Move,
    now: u64,
    book: &::rules::RuleBook,
) -> f32 {
    let mut factor = 1.0;
    if next.attack() && duel.riposte_until > now {
        factor /= book.duel.perfect.riposte_time;
    }
    let reaction = next.bounce() || next.broken() || next.ret();
    if reaction && duel.pace != DuelPace::Own {
        return factor * book.duel.speed.bounces[duel.pace as usize - 1];
    }
    if !(next.attack() || next.start()) {
        return factor;
    }
    let tired = if i32::from(duel.points) <= book.duel.meters.tired {
        book.duel.speed.tired
    } else {
        1.0
    };
    factor * swing_speed_with_rules(style, book) * tired
}

/// Returns true when `points` is at or below the tired threshold.
#[inline]
pub fn tired(points: i32) -> bool {
    tired_with_rules(points, &::rules::DEFAULTS)
}

/// [`tired`] reading a live [`rules::RuleBook`].
#[inline]
pub fn tired_with_rules(points: i32, book: &::rules::RuleBook) -> bool {
    points <= book.duel.meters.tired
}

/// Returns the side of an attacker's swing as seen by a blocker.
#[inline]
pub fn swing_side(mv: Move, attacker_yaw: f32, blocker_yaw: f32) -> Option<AimSide> {
    swing_side_with_rules(mv, attacker_yaw, blocker_yaw, &::rules::DEFAULTS)
}

/// [`swing_side`] reading a live [`rules::RuleBook`].
#[inline]
pub fn swing_side_with_rules(
    mv: Move,
    attacker_yaw: f32,
    blocker_yaw: f32,
    book: &::rules::RuleBook,
) -> Option<AimSide> {
    let mv = if mv.start() || mv.transition() {
        mv.data().chain_attack
    } else {
        mv
    };
    if unblockable(mv) {
        return None;
    }
    let toward_right = match mv.data().start {
        Quad::T => return Some(AimSide::Above),
        Quad::B => return None,
        Quad::TL | Quad::L | Quad::BL => -1.0,
        Quad::TR | Quad::R | Quad::BR => 1.0,
    };
    let right_of = |yaw: f32| math::angle_vectors([0.0, yaw, 0.0]).1;
    let along = toward_right * math::dot(right_of(attacker_yaw), right_of(blocker_yaw));
    if along > book.duel.targeted.side_on {
        Some(AimSide::Right)
    } else if along < -book.duel.targeted.side_on {
        Some(AimSide::Left)
    } else {
        None
    }
}

/// Returns `(swing_side, turn_side)` for targeted block checks and reticle UI.
#[inline]
pub fn aim_sides(
    blocker: &MotionState,
    turn: &Turn,
    attacker: &MotionState,
    mv: Move,
) -> (Option<AimSide>, Option<AimSide>) {
    aim_sides_with_rules(blocker, turn, attacker, mv, &::rules::DEFAULTS)
}

/// [`aim_sides`] reading a live [`rules::RuleBook`].
#[inline]
pub fn aim_sides_with_rules(
    blocker: &MotionState,
    turn: &Turn,
    attacker: &MotionState,
    mv: Move,
    book: &::rules::RuleBook,
) -> (Option<AimSide>, Option<AimSide>) {
    (
        swing_side_with_rules(mv, attacker.view[1], blocker.view[1], book),
        turn.side(),
    )
}

/// Returns true when `mv` is an active swing, start, or transition.
#[inline]
pub fn swinging(mv: Move) -> bool {
    mv.attack() || mv.start() || mv.transition()
}

/// One hostile fighter offered to the targeted block reticle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Near {
    pub distance: f32,
    pub in_front: bool,
    pub swing_began: Option<u64>,
}

/// Returns the index of the highest-priority threat in `near`, if any.
pub fn threat(near: &[Near]) -> Option<usize> {
    let range = threat_range();
    (near.iter().enumerate())
        .filter(|(_, near)| near.in_front && near.distance <= range)
        .min_by(|(_, a), (_, b)| {
            let began = |near: &Near| (near.swing_began.is_none(), near.swing_began);
            began(a)
                .cmp(&began(b))
                .then(a.distance.total_cmp(&b.distance))
        })
        .map(|(index, _)| index)
}

/// Returns true when a targeted block matches the incoming swing side.
#[inline]
pub fn aimed(swing: Option<AimSide>, turned: Option<AimSide>) -> bool {
    swing.is_none() || swing == turned
}

/// Returns the targeted-block perfect window in milliseconds.
#[inline]
pub fn aim_window_ms(normal_ms: u64) -> u64 {
    aim_window_ms_with_rules(normal_ms, &::rules::DEFAULTS)
}

/// [`aim_window_ms`] reading a live [`rules::RuleBook`].
#[inline]
pub fn aim_window_ms_with_rules(normal_ms: u64, book: &::rules::RuleBook) -> u64 {
    normal_ms * book.duel.targeted.window_percent / 100
}

/// Returns the reticle threat range in JA units.
#[inline]
pub fn threat_range() -> f32 {
    threat_range_with_rules(&::rules::DEFAULTS)
}

/// [`threat_range`] reading a live [`rules::RuleBook`].
#[inline]
pub fn threat_range_with_rules(book: &::rules::RuleBook) -> f32 {
    book.duel.targeted.threat_m / collision::UNIT
}

/// Returns the maximum Stamina cap for `level`.
#[inline]
pub fn cap(level: u8) -> u8 {
    cap_with_rules(level, &::rules::DEFAULTS)
}

/// [`cap`] reading a live [`rules::RuleBook`].
#[inline]
pub fn cap_with_rules(level: u8, book: &::rules::RuleBook) -> u8 {
    let most =
        u32::from(book.duel.sheet.base) + u32::from(book.duel.sheet.per_level) * u32::from(level);
    most.min(u32::from(book.duel.meters.points_max)) as u8
}

/// Returns the Stamina amount for a special move percentage of `cap`.
#[inline]
pub fn special_cost(percent: i32, cap: u8) -> i32 {
    (percent * i32::from(cap) / 100).max(1)
}

/// Returns true when a fighter with `points` Stamina may start a special move.
#[inline]
pub fn may_start_special(points: i32, cost: i32) -> bool {
    may_start_special_with_rules(points, cost, &::rules::DEFAULTS)
}

/// [`may_start_special`] reading a live [`rules::RuleBook`].
#[inline]
pub fn may_start_special_with_rules(points: i32, cost: i32, book: &::rules::RuleBook) -> bool {
    !tired_with_rules(points, book) && points >= cost
}

/// Returns the refill delay multiplier in thousandths for `con_modifier`.
#[inline]
pub fn refill_wait(con_modifier: i32) -> i64 {
    refill_wait_with_rules(con_modifier, &::rules::DEFAULTS)
}

/// [`refill_wait`] reading a live [`rules::RuleBook`].
#[inline]
pub fn refill_wait_with_rules(con_modifier: i32, book: &::rules::RuleBook) -> i64 {
    let [shortest, longest] = book.duel.sheet.refill_limits;
    (1000 - book.duel.sheet.con_refill * i64::from(con_modifier)).clamp(shortest, longest)
}

/// Returns the Reflex-adjusted perfect block window in milliseconds.
#[inline]
pub fn standing_window_ms(base_ms: u64, reflex: i32) -> u64 {
    standing_window_ms_with_rules(base_ms, reflex, &::rules::DEFAULTS)
}

/// [`standing_window_ms`] reading a live [`rules::RuleBook`].
#[inline]
pub fn standing_window_ms_with_rules(base_ms: u64, reflex: i32, book: &::rules::RuleBook) -> u64 {
    let [shortest, longest] = book.duel.sheet.window_limits_ms;
    let open = base_ms as i64 + book.duel.sheet.reflex_window_ms * i64::from(reflex);
    open.clamp(shortest as i64, longest as i64) as u64
}

/// Returns true when `sheet` is proficient with `weapon`.
#[inline]
pub fn proficient(sheet: &Sheet, weapon: &Weapon) -> bool {
    weapon
        .proficiency
        .is_none_or(|feat| sheet.feats.has(feat) || sheet.feats.has(feats::PROFICIENCY_ALL))
}

/// Returns the chance in thousandths that `attacker`'s swing with `weapon` hits
/// `blocker` defending with `blocker_weapon`.
#[inline]
pub fn block_chance(
    attacker: &Sheet,
    weapon: &Weapon,
    blocker: &Sheet,
    blocker_weapon: &Weapon,
    game: Game,
) -> i64 {
    block_chance_with_rules(
        attacker,
        weapon,
        blocker,
        blocker_weapon,
        game,
        &::rules::DEFAULTS,
    )
}

/// [`block_chance`] reading a live [`rules::RuleBook`].
#[inline]
pub fn block_chance_with_rules(
    attacker: &Sheet,
    weapon: &Weapon,
    blocker: &Sheet,
    blocker_weapon: &Weapon,
    game: Game,
    book: &::rules::RuleBook,
) -> i64 {
    let defending = forms::defending_with_rules(blocker, true, book);
    let (attack, mut defence) = damage::odds_with_rules(attacker, weapon, &defending, game, book);
    if !proficient(blocker, blocker_weapon) {
        defence -= book.duel.sheet.not_proficient;
    }
    damage::margin_with_rules(attack, defence, book)
}

/// Returns remaining Force points in percent of `pool`.
#[inline]
pub fn force(f: &Fighter, pool: u16) -> i32 {
    (f.fp / i32::from(pool.max(1))).max(0)
}

/// Returns current duel Stamina points on `f`.
#[inline]
pub fn meter(f: &Fighter) -> i32 {
    i32::from(f.saber.duel.points)
}

/// Moves `duel.points` by `points` within `0..=cap`.
#[inline]
pub fn shift_points(duel: &mut Duel, points: i32, cap: u8) {
    duel.points = (i32::from(duel.points) + points).clamp(0, i32::from(cap)) as u8;
}

/// Subtracts positive `points` from `f`'s duel Stamina bar.
#[inline]
pub fn spend(f: &mut Fighter, points: i32, cap: u8) {
    if points <= 0 {
        return;
    }
    shift_points(&mut f.saber.duel, -points, cap);
}

/// Adds non-negative `points` to `f`'s duel Stamina bar up to `cap`.
#[inline]
pub fn gain(f: &mut Fighter, points: i32, cap: u8) {
    shift_points(&mut f.saber.duel, points.max(0), cap);
}

/// Adjusts `f`'s duel Stamina bar by signed `points` within `0..=cap`.
#[inline]
pub fn change(f: &mut Fighter, points: i32, cap: u8) {
    if points < 0 {
        spend(f, -points, cap);
    } else {
        gain(f, points, cap);
    }
}

/// Returns true when `mv` is a Stamina-spending kick move.
#[inline]
pub fn charged_kick(mv: Move) -> bool {
    mv.kick() && mv != Move::HILT_BASH
}

/// Applies Stamina deduction when transitioning from `current` to `next`.
#[inline]
pub fn started(f: &mut Fighter, current: Move, next: Move, cap: u8) {
    started_with_rules(f, current, next, cap, &::rules::DEFAULTS);
}

/// [`started`] reading a live [`rules::RuleBook`].
#[inline]
pub fn started_with_rules(
    f: &mut Fighter,
    current: Move,
    next: Move,
    cap: u8,
    book: &::rules::RuleBook,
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

/// Returns true when `points` is enough for a weapon kick.
#[inline]
pub fn can_kick(points: i32) -> bool {
    can_kick_with_rules(points, &::rules::DEFAULTS)
}

/// [`can_kick`] reading a live [`rules::RuleBook`].
#[inline]
pub fn can_kick_with_rules(points: i32, book: &::rules::RuleBook) -> bool {
    points >= book.duel.kicks.uses
}

/// Returns the Stamina required for a bare-handed kick.
#[inline]
pub fn bare_kick_uses(special: bool, book: &::rules::RuleBook) -> i32 {
    match special {
        true => book.duel.kicks.special_uses,
        false => book.duel.kicks.bare_uses,
    }
}

/// Returns true when `points` is enough for a bare-handed kick.
#[inline]
pub fn can_bare_kick_with_rules(points: i32, special: bool, book: &::rules::RuleBook) -> bool {
    points >= bare_kick_uses(special, book)
}

/// Deducts Stamina for starting a bare-handed kick.
#[inline]
pub fn bare_kicked_with_rules(f: &mut Fighter, special: bool, cap: u8, book: &::rules::RuleBook) {
    spend(f, bare_kick_uses(special, book), cap);
}

/// Deducts Stamina for starting a bare-handed punch.
#[inline]
pub fn punched_with_rules(f: &mut Fighter, style: usize, cap: u8, book: &::rules::RuleBook) {
    let cost = book.duel.costs.punch[style.min(2)];
    spend(f, cost, cap);
}

/// Returns true when `points` is enough to attempt a grapple.
#[inline]
pub fn can_grab(points: i32) -> bool {
    can_grab_with_rules(points, &::rules::DEFAULTS)
}

/// [`can_grab`] reading a live [`rules::RuleBook`].
#[inline]
pub fn can_grab_with_rules(points: i32, book: &::rules::RuleBook) -> bool {
    points >= book.duel.grab.miss_uses
}

/// Deducts Stamina when attempting a grapple.
#[inline]
pub fn grabbed(f: &mut Fighter, cap: u8) {
    grabbed_with_rules(f, cap, &::rules::DEFAULTS);
}

/// [`grabbed`] reading a live [`rules::RuleBook`].
#[inline]
pub fn grabbed_with_rules(f: &mut Fighter, cap: u8, book: &::rules::RuleBook) {
    spend(f, book.duel.grab.miss_uses, cap);
}

/// Deducts additional Stamina when a grapple connects.
#[inline]
pub fn grab_held_with_rules(f: &mut Fighter, cap: u8, book: &::rules::RuleBook) {
    spend(f, book.duel.grab.hold_uses, cap);
}

/// Deducts Stamina when starting a weapon kick.
#[inline]
pub fn kicked(f: &mut Fighter, cap: u8) {
    kicked_with_rules(f, cap, &::rules::DEFAULTS);
}

/// [`kicked`] reading a live [`rules::RuleBook`].
#[inline]
pub fn kicked_with_rules(f: &mut Fighter, cap: u8, book: &::rules::RuleBook) {
    spend(f, book.duel.kicks.uses, cap);
}

/// Deducts Stamina when a creature enters a parry or knockaway move.
#[inline]
pub fn creature_blocked(f: &mut Fighter, style: Option<Style>, current: Move, next: Move, cap: u8) {
    creature_blocked_with_rules(f, style, current, next, cap, &::rules::DEFAULTS);
}

/// [`creature_blocked`] reading a live [`rules::RuleBook`].
#[inline]
pub fn creature_blocked_with_rules(
    f: &mut Fighter,
    style: Option<Style>,
    current: Move,
    next: Move,
    cap: u8,
    book: &::rules::RuleBook,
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
