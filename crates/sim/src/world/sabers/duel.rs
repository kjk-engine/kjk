//! The duel modes in the blades' step (`saber::duel`, `docs/SABER-RULES.md`):
//! read only when the session plays one of them (`Step::rules`).
//!
//! - **Upkeep** (each tick, before the sweeps): every character's
//!   Stamina refills (`duel::meter::refill`), and every blade wielder has
//!   the unblockable warning, a worn
//!   hilt breaking once its swing ends, and what blows that landed on the
//!   step before give their strikers (`duel::meter::rewarded`). A player's
//!   held block becomes a perfect block when the player presses attack
//!   soon after the blow (`duel_late_perfect`).
//! - **Exchanges**: a blow meeting a blade, or a body that blocks it from
//!   the front (a player holding block, a creature that can), is decided
//!   once a swing a body (`duel_turned`, the swing's verdict): a lock by
//!   the setting's chance, else `duel::exchange::resolve`, whose costs,
//!   moves and disarms are applied here.
//! - **Thrown sabers, kicks and locks** by the duel's rules, and bolts
//!   (`bolt_block`).
//!
//! Every roll is the server's stream, in id order.

use super::Hit;
use super::{Man, Step};
use crate::combat::damage::Source;
use crate::combat::fighter::{Event, Location, Outcome};
use crate::combat::saber::clash::{self, roll_between};
use crate::combat::saber::defence::{self, BoltFate};
use crate::combat::saber::duel::exchange::{self, Guard, Kicked, Side, Took};
use crate::combat::saber::duel::{self, Pace, aim, meter, shots};
use crate::combat::saber::{Blocked, Change, Kit, Move, Style, Thrown, kick, moves, power};
use crate::combat::sheet::flags;
use crate::combat::{Fighter, Sheet};
use crate::combat::{mind, pace};
use crate::math::{self, Vec3};
use crate::motion::{self, MotionState};
use crate::rng::SimRng;

/// The heavy staggers a fighter is thrown into, one at random.
const STAGGERS: [Move; 6] = [
    Move::H1_T_,
    Move::H1_TR,
    Move::H1_TL,
    Move::H1_BL,
    Move::H1_B_,
    Move::H1_BR,
];
/// An attack's bounces, one at random (the style's own by its group).
const BOUNCES: [Move; 7] = [
    Move::B1_BL,
    Move::B1_BR,
    Move::B1_TL,
    Move::B1_TR,
    Move::B1_T_,
    Move::B1__L,
    Move::B1__R,
];
/// The knockaways a spent blocker is knocked aside into.
const ASIDE: [Move; 5] = [
    Move::K1_T_,
    Move::K1_TR,
    Move::K1_TL,
    Move::K1_BL,
    Move::K1_BR,
];
/// The stumbles of an absorbed kick on a low meter.
const STUMBLES: [motion::Anim; 3] = [
    motion::Anim::BOTH_PAIN1,
    motion::Anim::BOTH_PAIN2,
    motion::Anim::BOTH_PAIN3,
];

/// One of `list` at random.
fn pick<T: Copy>(rng: &mut SimRng, list: &[T]) -> T {
    list[roll_between(rng, 0, list.len() as i32 - 1) as usize]
}

/// A chance of `percent` in 100.
fn chance(rng: &mut SimRng, percent: i32) -> bool {
    roll_between(rng, 1, 100) <= percent
}

impl Man {
    /// A master of the blade: `master::LEVEL` levels or more. It wins saber
    /// locks against a character of a lower level, and its double-bladed
    /// lightsaber never wears down.
    fn is_master(&self, book: &rules::RuleBook) -> bool {
        self.sheet.level >= book.duel.master.level
    }

    /// The most block points its level lets it hold (`standing::cap_with_rules`).
    fn cap(&self, book: &rules::RuleBook) -> u8 {
        duel::standing::cap_with_rules(self.sheet.level, book)
    }

    fn running(&self) -> bool {
        motion::anim::is_run(self.ps.legs.anim)
    }

    fn meter(&self) -> i32 {
        meter::meter(&self.f)
    }

    /// Its health left, in percent of its most.
    fn health(&self) -> i32 {
        self.f.hp / i32::from(self.sheet.max_hp.max(1))
    }

    /// A creature's melee blade that is not a lightsaber (a sword, a
    /// vibroblade, claws) in a fight: it is not lit before the creature's
    /// first swing, but it guards from the fight's start.
    fn melee_ready(&self, now: u64) -> bool {
        self.f.alive()
            && self.f.saber.thrown.is_none()
            && self.blade().is_some_and(|blade| !blade.saber)
            && (self.f.target.is_some() || self.f.in_combat(now))
    }

    /// A creature that blocks of itself (`docs/SABER-RULES.md` 10): its
    /// saber lit in hand (or a melee blade in a fight), standing free on the ground, not in a scene,
    /// a special, a broken move, a bounce, a knockaway, an attack, or an in-between swing phase
    /// (windup, follow-through return, or chain transition).
    fn guards(&self, now: u64) -> bool {
        let saber = &self.f.saber;
        let mv = saber.current_move;
        !self.keyed
            && (self.saber_out() || self.melee_ready(now))
            && !self.scene
            && self.f.hp > duel::LAST_HEALTH
            && !saber.floored()
            && !saber.locked(now)
            && !mv.special()
            && !mv.broken()
            && !mv.bounce()
            && !mv.knockaway()
            && !mv.attack()
            && !mv.in_between()
            && self.ps.ground.is_some()
            && !motion::roll_playing(&self.ps, self.ps.legs.anim)
    }
}

impl Step<'_> {
    /// Step 4 under a duel mode: every character's Stamina refill, and the
    /// rest of every blade wielder's duel upkeep (see the module
    /// documentation); in a scene, its meters held (`meter::scene`).
    pub(super) fn duel_upkeep(&mut self) {
        let now = self.now;
        let book = self.book;
        let rewards = self.rewards();
        for (at, killed) in rewards {
            let cap = self.men[at].cap(book);
            let man = &mut self.men[at];
            let player = man.keyed;
            meter::rewarded_with_rules(&mut man.f, player, killed, cap, book);
        }
        for at in 0..self.men.len() {
            let man = &self.men[at];
            if !man.f.alive() {
                continue;
            }
            if man.scene {
                let (player, cap) = (man.keyed, man.cap(book));
                meter::scene(&mut self.men[at].f, player, cap);
                continue;
            }
            let saber = &man.f.saber;
            let mv = saber.current_move;
            let unarmed_busy = man.f.grapple.is_some()
                || man.f.unarmed.kick_charge_ms > 0
                || crate::motion::anim::is_kick(man.ps.legs.anim)
                || crate::motion::anim::is_kick(man.ps.torso.anim)
                || crate::motion::is_grapple(man.ps.torso.anim)
                || (man.ps.torso.timer > 0
                    && matches!(
                        man.ps.torso.anim,
                        crate::motion::Anim::BOTH_MELEE1 | crate::motion::Anim::BOTH_MELEE2
                    ));
            let rest = meter::Rest {
                player: man.keyed,
                cap: man.cap(book),
                constitution: man.kit.constitution,
                on_ground: man.ps.ground.is_some(),
                stance: meter::Stance::of_with_rules(&man.ps, book),
                floored: saber.floored(),
                locked: saber.locked(now),
                busy: mv.attack()
                    || mv.in_between()
                    || mv.parry()
                    || mv.bounce()
                    || mv.broken()
                    || unarmed_busy,
                thrown: saber.thrown.is_some(),
                shaken: mv.broken()
                    || mv.bounce()
                    || mv.knockaway()
                    || mv.parry()
                    || saber.blocked != Blocked::None,
                recovering: man.f.force.recover_until > now,
                under_fire: !man.keyed
                    && defence::bolts_turned_lately_with_rules(&man.f, self.tick, self.msec, book)
                        > 0,
            };
            let man = &mut self.men[at];
            meter::refill_with_rules(&mut man.f, rest, now, book);
            if man.blade().is_none() {
                continue;
            }
            let saber = &mut man.f.saber;
            saber.duel.warn = duel::unblockable(saber.current_move);
            // A perfect parry ends with its length, or when a new move
            // replaces the ready move it plays over.
            if saber.current_move != Move::READY || now >= saber.duel.parry_until {
                saber.duel.parry = 0;
            }
            // A broken staff is a new weapon once put away and lit again:
            // both blades back, the style fitted to them on the next step.
            if !saber.on && saber.duel.broken {
                saber.duel.broken = false;
                saber.duel.wear = 0;
                saber.second_off = false;
            }
            let worn = saber.duel.wear >= book.duel.wear.levels[1];
            if worn && !saber.duel.broken && !saber.current_move.attack() {
                self.duel_break(at);
            }
        }
        for d in 0..self.men.len() {
            self.duel_late_perfect(d);
        }
    }

    /// A player's held block that a late press of attack turns into a
    /// perfect block (`docs/SABER-RULES.md` 3). The blow is the player's
    /// newest parry, and it was not a perfect block. The ordinary block
    /// stopped the blow, and a perfect block at the time of the blow would
    /// have blocked it perfectly (`Duel::late_swing`). The player pressed
    /// attack with block held no more than `perfect::LATE_GRACE_MS` after
    /// the blow, and the attacker is still bouncing off the block. With
    /// targeted blocks on, the aim at the press must also point toward the
    /// side of the swing that delivered the blow. The perfect block's rewards, its
    /// penalties for the attacker and its moves are applied on top of what
    /// the ordinary block did.
    fn duel_late_perfect(&mut self, d: usize) {
        let now = self.now;
        let book = self.book;
        let man = &self.men[d];
        let state = &man.f.saber.duel;
        if !man.keyed || !state.block_held || !state.aimed || man.f.saber.locked(now) {
            return;
        }
        let Some(swung) = state.late_swing else {
            return;
        };
        let Some(blow) = (man.f.newest()).find(|event| event.result == Outcome::Parried) else {
            return;
        };
        let ago = self.tick.saturating_sub(blow.tick) * u64::from(self.msec);
        let blow_at = now.saturating_sub(ago);
        let late = state.aimed_at.saturating_sub(blow_at);
        if state.perfect_at >= blow_at || !exchange::in_late_grace_with_rules(late, book) {
            return;
        }
        let point = blow.at.map_or(man.ps.origin, |at| at.map(|v| v as f32));
        let Some(a) = blow.by.and_then(|by| self.find(by)) else {
            return;
        };
        if !self.pair_rules(a, d).blade_exchange()
            || !self.men[a].f.alive()
            || !self.men[a].f.saber.current_move.bounce()
            || !self.aimed_at(d, a, swung)
        {
            return;
        }
        let points = i32::from(self.men[a].f.saber.duel.points);
        let x = exchange::Exchange::late_perfect_with_rules(points, book);
        self.duel_apply(a, d, point, &x);
    }

    /// Who earns from the blows that landed on the step before: each
    /// weapon's hit on a foe, by its striker (a blade wielder, neither in a
    /// scene: KOTOR's rules pay no meter), and whether it killed.
    fn rewards(&self) -> Vec<(usize, bool)> {
        let last = self.tick.saturating_sub(1);
        let mut out = Vec::new();
        for (d, victim) in self.men.iter().enumerate() {
            for event in victim.f.events.iter().flatten() {
                let landed = matches!(
                    event.result,
                    Outcome::Hit | Outcome::Critical | Outcome::Automatic
                );
                if event.tick != last || !landed || event.weapon.is_none() {
                    continue;
                }
                let Some(at) = event.by.and_then(|by| self.find(by)) else {
                    continue;
                };
                if self.men[at].blade().is_some()
                    && self.foes(at, d)
                    && self.pair_rules(at, d).blade_exchange()
                {
                    out.push((at, !victim.f.alive()));
                }
            }
        }
        out
    }

    /// `at`'s worn staff breaks (`docs/SABER-RULES.md` 9.1): it fights on
    /// with one blade (`Duel::broken`, the weapon step), pushed back and
    /// staggered.
    fn duel_break(&mut self, at: usize) {
        let push = self.book.duel.wear.push;
        let man = &mut self.men[at];
        man.f.saber.duel.broken = true;
        let (forward, ..) = math::angle_vectors([0.0, man.ps.view[1], 0.0]);
        man.ps.velocity = math::mad(man.ps.velocity, -push, forward);
        self.duel_took(at, Took::Stagger, None);
    }

    /// How `d` blocks a non-blade blow from `from` (e.g. a thrown saber).
    pub(super) fn duel_guard(&mut self, d: usize, from: Vec3, by: Option<(usize, Move)>) -> Guard {
        let down = self.guard_down(d, by);
        self.duel_guard_when(d, from, None, by, down)
    }

    /// How `d` blocks a swinging blade from `from` entering at `point` along
    /// `direction`, of the swing of `by`.
    pub(super) fn duel_guard_blade(
        &mut self,
        d: usize,
        from: Vec3,
        point: Vec3,
        direction: Vec3,
        by: Option<(usize, Move)>,
    ) -> Guard {
        let down = self.guard_down(d, by);
        self.duel_guard_when(d, from, Some((point, direction)), by, down)
    }

    /// `duel_guard` when `down` says whether a creature's guard is not up
    /// yet (`guard_down`). When `blade` is `Some((point, direction))`, the
    /// hybrid torso-cylinder block arc is used; otherwise the flat front cone
    /// (`duel.block.cone` for players, `duel.block.npc_cone` for NPCs). A
    /// player's perfect guard against the swing of `by` that targeted blocks
    /// find not aimed (`aimed_at`) is an ordinary aimed guard.
    fn duel_guard_when(
        &mut self,
        d: usize,
        from: Vec3,
        blade: Option<(Vec3, Vec3)>,
        by: Option<(usize, Move)>,
        down: bool,
    ) -> Guard {
        let book = self.book;
        let man = &self.men[d];
        if man.keyed && !man.saber_out() {
            return Guard::None;
        }
        let npc = !man.keyed;
        let ahead = match blade {
            Some((point, direction)) => duel::blade_in_front_with_rules(
                man.ps.origin,
                man.ps.view[1],
                npc,
                from,
                point,
                direction,
                book,
            ),
            None => {
                let threshold = if npc {
                    book.duel.block.npc_cone
                } else {
                    book.duel.block.cone
                };
                crate::combat::saber::defence::blade_arc_check(
                    man.ps.origin,
                    man.ps.view[1],
                    threshold,
                    from,
                    from,
                    [0.0; 3],
                    book,
                )
            }
        };
        if man.keyed {
            return match man.f.saber.duel.guard(self.now) {
                _ if !ahead => Guard::None,
                Guard::Perfect if by.is_some_and(|(a, mv)| !self.aimed_at(d, a, mv)) => {
                    Guard::Active
                }
                guard => guard,
            };
        }
        if !man.guards(self.now) || down {
            return Guard::None;
        }
        let lucky = book.duel.block.fallback * book.duel.difficulty.level as u32;
        if ahead || (lucky > 0 && self.rng.below(1000) < lucky) {
            Guard::Npc
        } else {
            Guard::None
        }
    }

    /// Whether `d`'s perfect block meets `a`'s swing of the move `mv` aimed,
    /// as targeted blocks ask (`aim::aimed`): the swing has no side, or
    /// `d`'s last camera turn points toward the side that the swing comes
    /// from. Without targeted blocks every perfect block is aimed.
    fn aimed_at(&self, d: usize, a: usize, mv: Move) -> bool {
        if !self.targeted || !self.pair_rules(a, d).perfect_blocks() {
            return true;
        }
        let (me, them) = (&self.men[d], &self.men[a]);
        let (swing, turned) =
            aim::sides_with_rules(&me.ps, &me.f.saber.turn, &them.ps, mv, self.book);
        aim::aimed(swing, turned)
    }

    /// A creature's guard is not up yet: it was hit less than its tier's
    /// lockout ago (`pace::hit_lock_ms`), or the swing of `by` began less than
    /// the guard delay of its tier ago (`pace::guard_delay_ms`, one draw for
    /// each swing and victim, from the swing's own start, plus
    /// `pace::side_switch_ms` when the creature parried a swing on a different
    /// side within `ai.duelling.tiers.switch_window_ms`). A body that does
    /// not guard like a creature, and a blow with no swing of a body (a thrown
    /// saber), has no delay.
    fn guard_down(&self, d: usize, by: Option<(usize, Move)>) -> bool {
        let man = &self.men[d];
        if !man.guards(self.now) {
            return false;
        }
        let book = self.book;
        let tier = man.f.mind.pace.tier;
        let hit_ms = man
            .f
            .newest()
            .find(|event| {
                matches!(
                    event.result,
                    Outcome::Hit | Outcome::Critical | Outcome::Automatic
                )
            })
            .map(|event| self.tick.saturating_sub(event.tick) * u64::from(self.msec));
        let last_parry_side = man
            .f
            .newest()
            .find(|event| event.result == Outcome::Parried)
            .filter(|event| {
                self.tick.saturating_sub(event.tick) * u64::from(self.msec)
                    <= book.ai.duelling.tiers.switch_window_ms
            })
            .and_then(|event| event.at)
            .and_then(|at| {
                use crate::skeleton::Met;
                let point = at.map(|v| v as f32);
                match duel::parry_met_with_rules(
                    man.ps.origin,
                    man.ps.eye_height,
                    man.ps.view[1],
                    point,
                    false,
                    book,
                ) {
                    Met::Left | Met::LowLeft => Some(aim::Side::Left),
                    Met::Right | Met::LowRight => Some(aim::Side::Right),
                    Met::Centre => Some(aim::Side::Above),
                    Met::Behind => None,
                }
            });
        let swing = by.and_then(|(a, mv)| {
            let began = self.men[a].f.saber.duel.swing_began;
            if began == 0 {
                return None;
            }
            let mut rng = SimRng::new(began, u64::from(man.id.0));
            let mut delay = pace::guard_delay_ms_with_rules(tier, &mut rng, book);
            let incoming_side =
                aim::swing_side_with_rules(mv, self.men[a].ps.view[1], man.ps.view[1], book);
            if let (Some(prev), Some(next)) = (last_parry_side, incoming_side)
                && prev != next
            {
                delay = delay.saturating_add(pace::side_switch_ms_with_rules(tier, book));
            }
            Some((self.now.saturating_sub(began), delay))
        });
        pace::guard_is_down_with_rules(tier, hit_ms, swing, book)
    }

    /// `at` as the exchange reads it, guarding by `guard`, with `odds`: the
    /// chance its swing would hit the other side and whether that swing is
    /// a critical hit (`duel_odds`). Only the attacking side's `odds` are
    /// ever read, in `exchange::Deal::blocker_pays`, so the blocking side
    /// is given `Side::NO_ODDS` and nothing is drawn for it.
    fn duel_side(&self, at: usize, guard: Guard, defending: bool, odds: (i64, bool)) -> Side {
        let fencer = self.fencer(at, defending);
        let man = &self.men[at];
        let mv = man.f.saber.current_move;
        let state = &man.f.saber.duel;
        let (chance, critical) = odds;
        Side {
            npc: !man.keyed,
            points: i32::from(state.points),
            chance,
            critical,
            heavy: duel::heavy(man.style()),
            heavy_break: false,
            power: fencer.power,
            attacking: fencer.attacking,
            faking: state.fake,
            kata: mv.kata(),
            unblockable: duel::unblockable(mv),
            lunge: duel::lunge_or_spin(mv) || state.charging,
            super_break: power::final_break_won(man.ps.torso.anim),
            guard,
            block_cost_permille: if defending {
                self.block_cost_permille(at)
            } else {
                exchange::PLAIN_BLOCK_COST
            },
        }
    }

    /// Whether `a`'s blow at `d` (its blade met, `met`, or its body) is
    /// stopped: decided once a swing a body, kept as the swing's verdict
    /// (as KOTOR's chance to miss is under JA's rules, `turned`). A body
    /// that does not block lets the blow on undecided.
    pub(super) fn duel_turned(
        &mut self,
        a: usize,
        d: usize,
        point: Vec3,
        direction: Option<Vec3>,
        met: bool,
    ) -> bool {
        let victim = self.men[d].id;
        if let Some(turned) = self.men[a].f.swing.verdict(victim) {
            return turned;
        }
        let from = self.men[a].ps.origin;
        if self.men[a].f.swing.has_hurt(victim) {
            self.men[a].f.swing.pass(victim, point, self.now);
            return false;
        }
        // A creature whose guard is not up yet lets the blow on without a
        // parry, while a met blade-on-blade swing still drains the attacker.
        let swung = self.men[a].f.saber.current_move;
        if self.guard_down(d, Some((a, swung))) {
            if !met {
                return false;
            }
            let stops = self.duel_meet(a, d, point, true, Guard::None, swung);
            let swing = &mut self.men[a].f.swing;
            if stops {
                swing.turn(victim, point, self.now);
            } else {
                swing.pass(victim, point, self.now);
            }
            return stops;
        }
        // A creature parries every swing its block can pay for, as a player
        // does: the sheets are counted once, in what the block costs
        // (`duel_odds`), so no attack roll decides whether its guard holds.
        let blade = direction.map(|dir| (point, dir));
        let guard = self.duel_guard_when(d, from, blade, Some((a, swung)), false);
        let stops = (met || guard != Guard::None) && self.duel_meet(a, d, point, met, guard, swung);
        let swing = &mut self.men[a].f.swing;
        if stops {
            swing.turn(victim, point, self.now);
        } else {
            swing.pass(victim, point, self.now);
        }
        stops
    }

    /// What `a`'s swing is worth against `d` under the Advanced rules: the
    /// chance in a thousand that it would hit `d` (`standing::block_chance`,
    /// from `a`'s attack bonus with the weapon in hand against `d`'s
    /// Defense, lowered when `d` has no proficiency feat for the weapon it
    /// blocks with), and whether KOTOR's attack roll makes it a critical
    /// hit. The chance is a steady multiplier on what the block costs, so a
    /// well-timed block never fails on a roll; the d20 is rolled for the
    /// critical hit alone, and a critical is confirmed as every other hit's
    /// is (`damage::confirming`). Both draws are made only here, under the
    /// Advanced rules.
    fn duel_odds(&mut self, a: usize, d: usize) -> (i64, bool) {
        use crate::combat::damage;
        use crate::world::firing::in_hand_with_rules;
        let book = self.book;
        let (att, def) = (&self.men[a], &self.men[d]);
        let game = self.level.game();
        let weapon = att.kit.swing_with_rules(
            att.style(),
            in_hand_with_rules(&att.sheet, &att.f, att.f.hand, book),
            game,
            book,
        );
        let blocking = in_hand_with_rules(&def.sheet, &def.f, def.f.hand, book);
        let chance = duel::standing::block_chance_with_rules(
            &att.sheet, &weapon, &def.sheet, &blocking, game, book,
        );
        let defending = crate::combat::forms::defending_with_rules(
            &def.sheet,
            def.f.target == Some(att.id),
            book,
        );
        let odds = damage::confirming_with_rules(
            &att.sheet,
            damage::odds_with_rules(&att.sheet, &weapon, &defending, game, book),
            book,
        );
        let die = book.interaction.checks.die;
        let d20 = i64::from(self.rng.below(die)) + 1;
        let rng = &mut *self.rng;
        let critical = damage::critical(d20, &weapon, &defending, Some(odds), &mut || {
            i64::from(rng.below(die)) + 1
        });
        (chance, critical)
    }

    /// The exchange between `a`'s blow and `d`'s blade at `point`: a lock
    /// by the setting's chance (`locks::SETTING` in `locks::ODDS_OF`) when
    /// the exchange would try one, else its decision applied, and a lock
    /// it forces. Both fighters record a parry, unless the blow struck the
    /// blade of a fighter who does not guard and goes on
    /// (`Exchange::passed`). `swung` is the move `a` played when its blade
    /// met `d`. Whether the blow is stopped.
    pub(super) fn duel_meet(
        &mut self,
        a: usize,
        d: usize,
        point: Vec3,
        met: bool,
        guard: Guard,
        swung: Move,
    ) -> bool {
        let tick = self.tick;
        let (ida, idd) = (self.men[a].id, self.men[d].id);
        let (wa, wd) = (self.men[a].delivery(), self.men[d].delivery());
        let at = if met {
            point
        } else {
            self.parried_at(d, point)
        };
        let parried = |step: &mut Self| {
            if met {
                step.men[a].record(idd, Outcome::Parried, tick, wd, point);
            }
            step.men[d].record(ida, Outcome::Parried, tick, wa, at);
        };
        for man in [a, d] {
            self.men[man].f.combat_until = self.now + crate::world::COMBAT_MS;
        }
        // The attacker's swing against the blocker, drawn once for this
        // exchange and read by both `duel_side` calls. Nothing is drawn for
        // the blocking side, whose chance and critical hit no rule reads.
        let odds = self.duel_odds(a, d);
        let (mut side_a, side_d) = (
            self.duel_side(a, Guard::None, false, odds),
            self.duel_side(d, guard, true, Side::NO_ODDS),
        );
        // A fighter who neither guards nor swings does not lock blades: the
        // swing that strikes its blade goes on.
        let book = self.book;
        let idle = guard == Guard::None && !side_d.attacking;
        if !idle
            && exchange::lock_chance(&side_a, &side_d)
            && roll_between(self.rng, 1, book.duel.locks.odds_of) <= book.duel.locks.setting
            && !self.men[d].player_at_rest()
            && self.try_lock(a, d)
        {
            parried(self);
            return true;
        }
        // Roll strong-style guard crush against a non-perfect block.
        let may_crush = side_a.heavy
            && !side_a.unblockable
            && !side_a.faking
            && !side_a.super_break
            && !(met && side_d.attacking)
            && !(side_a.lunge && exchange::tired_with_rules(side_d.points, book))
            && matches!(guard, Guard::Held | Guard::Active | Guard::Npc);
        if may_crush {
            let pct = exchange::heavy_break_chance_with_rules(side_a.chance, side_d.points, book);
            side_a.heavy_break = pct > 0 && self.rng.below(100) < pct;
        }
        let x = exchange::resolve_with_rules(&side_a, &side_d, met, book);
        if !x.passed {
            parried(self);
            let upgradeable =
                exchange::late_upgradeable_with_rules(&side_a, &side_d, met, &x, book);
            self.men[d].f.saber.duel.late_swing = upgradeable.then_some(swung);
        }
        #[cfg(feature = "probes")]
        duel::tap::tell(duel::tap::Tapped::Exchange {
            tick,
            a: ida,
            d: idd,
            guard,
            points: [side_a.points, side_d.points],
            took: x.took,
            perfect: x.perfect,
            stopped: x.stopped,
            met,
            emptied: x.emptied,
        });
        self.duel_apply(a, d, at, &x);
        if x.forced_lock && self.try_lock(a, d) {
            return true;
        }
        x.stopped
    }

    /// The factor, in thousandths, by which a mod style or a lightsaber
    /// move hook scales what `d`'s block spends (`hooks::MoveSite`). The
    /// exchange applies it to a block's cost only (`exchange::Side`).
    fn block_cost_permille(&self, d: usize) -> u32 {
        let man = &self.men[d];
        self.moves
            .eval_for_kit(
                man.id,
                Some(man.style()),
                man.f.stance_set,
                man.f.saber.current_move,
                man.f.last_command.extra,
                &man.kit,
            )
            .map_or(exchange::PLAIN_BLOCK_COST, |moves| {
                moves.block_cost_permille
            })
    }

    /// An exchange's costs, gains, perfect block, wear and moves.
    fn duel_apply(&mut self, a: usize, d: usize, point: Vec3, x: &exchange::Exchange) {
        let now = self.now;
        let book = self.book;
        for (i, at) in [a, d].into_iter().enumerate() {
            let cap = self.men[at].cap(book);
            let man = &mut self.men[at];
            meter::change(&mut man.f, x.points[i], cap);
        }
        if x.perfect {
            // One press of attack makes at most one perfect block, so the
            // perfect block closes the window that the press opened.
            let state = &mut self.men[d].f.saber.duel;
            state.perfect_at = now;
            state.perfect_until = 0;
            if x.riposte {
                let attacker = &mut self.men[a].f;
                attacker.weapon_wait_ms = attacker
                    .weapon_wait_ms
                    .max(book.duel.perfect.riposte_freeze_ms);
                attacker.saber.chain = 0;
                self.men[d].f.saber.duel.riposte_until = now + book.duel.perfect.riposte_ms;
            }
        }
        let parried = matches!(
            x.took[1],
            Took::Parry | Took::WearyParry | Took::KnockedAside
        );
        if x.stopped && !x.perfect && parried {
            self.duel_wear(a, d);
            if !self.men[d].keyed {
                let state = &mut self.men[d].f.saber.duel;
                state.refill_at = state.refill_at.max(now + book.duel.refill.parry_hold_ms);
            }
        }
        let mut took = self.duel_parry(d, x, point);
        // An empty block's disarm that the guard refuses (a blade that is not
        // a lightsaber, a lock, a scene, a disarm just made) knocks the
        // blocker down instead: a critical hit is a hard one.
        if x.emptied && took == Took::Disarm {
            took = if self.duel_disarm(d, book.duel.gains.disarmed) {
                Took::Nothing
            } else {
                Took::KnockedDown
            };
        }
        self.duel_took(a, x.took[0], Some(point));
        self.duel_took(d, took, Some(point));
    }

    /// The perfect parry `d` plays after exchange `x`, met at `point`
    /// (`docs/SABER-RULES.md` 3.1), and what it takes besides. It plays
    /// after a perfect block of a blockable blow and after a creature's
    /// good parry, when `d`'s stance set has the parry for where the blades
    /// met and `d`'s weapon. The parry is not a saber move: `d` stays in
    /// the ready move, its torso plays the parry over it, and its weapon
    /// timer is set to a random 150 to 300 ms after a perfect block, or 300
    /// to 600 ms after a good parry (`duel::parry_wait`). It is skipped, with the
    /// perfect block's rewards kept, while `d` is in a transition, a
    /// bounce, a knockaway, an attack or a broken move, rolling, down, or
    /// raising or lowering its blade. A perfect block of an unblockable
    /// blow plays no parry. A fighter whose set lacks the parry, and a
    /// skipped good parry, take what the exchange gave.
    fn duel_parry(&mut self, d: usize, x: &exchange::Exchange, point: Vec3) -> Took {
        let book = self.book;
        let took = x.took[1];
        let perfect = took == Took::Knockaway && x.perfect;
        if !perfect && !(x.good && took == Took::Parry) {
            return took;
        }
        let man = &self.men[d];
        let saber = &man.f.saber;
        // Any melee weapon in hand parries a blow from behind: neither the
        // Jedi Defense feat nor the weapon's proficiency feat changes how a
        // block plays under the Advanced rules, and this path is the
        // Advanced rules' alone.
        let met = duel::parry_met_with_rules(
            man.ps.origin,
            man.ps.eye_height,
            man.ps.view[1],
            point,
            man.blade().is_some(),
            book,
        );
        let index = met.perfect(duel::parry_blades(saber.style), x.good && !perfect);
        let Some(sequence) =
            (self.level.anims.stances()).and_then(|sets| sets.perfect(man.f.stance_set, index))
        else {
            return took;
        };
        if perfect && x.took[0] == Took::Disarm {
            return Took::Nothing;
        }
        let mv = saber.current_move;
        let skipped = mv.transition()
            || mv.bounce()
            || mv.knockaway()
            || mv.attack()
            || mv.broken()
            || saber.floored()
            || saber.change != Change::None
            || motion::roll_playing(&man.ps, man.ps.legs.anim);
        if skipped {
            return if perfect { Took::Nothing } else { took };
        }
        let length = i64::from(sequence.frames) * i64::from(sequence.frame_lerp.abs());
        let wait = duel::parry_wait_with_rules(
            perfect,
            |low, high| roll_between(self.rng, low, high),
            book,
        );
        let now = self.now;
        let f = &mut self.men[d].f;
        f.weapon_wait_ms = wait;
        let saber = &mut f.saber;
        saber.current_move = Move::READY;
        saber.blocked = Blocked::None;
        saber.duel.pace = Pace::Own;
        saber.duel.parry = index + 1;
        saber.duel.parry_at = now;
        saber.duel.parry_until = now + length.max(0) as u64;
        Took::Nothing
    }

    /// `d`'s staff worn by `a`'s blocked blow (`docs/SABER-RULES.md` 9.1):
    /// a double-bladed lightsaber's alone (KOTOR's sabers with a hilt that
    /// can break in two), not a master's, nor thrown or locked.
    fn duel_wear(&mut self, a: usize, d: usize) {
        let book = self.book;
        let (att, def) = (&self.men[a], &self.men[d]);
        let staff = def.blade().is_some_and(|blade| blade.saber && blade.double);
        if !staff
            || def.is_master(book)
            || !meter::wears_with_rules(def.keyed, book)
            || def.f.saber.duel.broken
            || def.f.saber.thrown.is_some()
            || def.f.saber.lock.is_some()
        {
            return;
        }
        let mv = att.f.saber.current_move;
        let special = mv.special() || duel::unblockable(mv);
        let raging = att.f.force.rage_until > self.now;
        let worn = meter::wear_of_with_rules(
            att.style(),
            special,
            raging,
            i32::from(def.f.saber.duel.points),
            book,
        );
        let now = self.now;
        meter::wear_with_rules(&mut self.men[d].f.saber.duel, worn, now, book);
    }

    /// What `at` plays after an exchange (`exchange::Took`), as the blade's
    /// step will react to it (`Blocked`): its swing bounced, an attack's
    /// bounce, a stagger, a knockaway (where the blow came in, `point`),
    /// a parry, a disarm. No stagger for one down or whose saber is away.
    fn duel_took(&mut self, at: usize, mut took: Took, point: Option<Vec3>) {
        // A disarm the guard refuses cancels the swing: it bounces.
        if took == Took::Disarm {
            if self.duel_disarm(at, self.book.duel.gains.disarmed)
                || !self.men[at].f.saber.current_move.attack()
            {
                return;
            }
            took = Took::Bounce(Pace::Blocked);
        }
        if took == Took::KnockedDown {
            let now = self.now;
            let down_ms = self.book.saber_moves.kicks.down_ms;
            self.men[at].f.knock_down(now, down_ms);
            return;
        }
        let man = &self.men[at];
        let saber = man.f.saber;
        let reeling = matches!(
            took,
            Took::HeavyStagger | Took::Stagger | Took::AttackBounce | Took::KnockedAside
        );
        if reeling && (saber.floored() || saber.thrown.is_some()) {
            return;
        }
        let guard = |man: &Man| {
            point.map(|point| defence::parry_for_with_rules(&man.ps, point, false, self.book))
        };
        let (mv, blocked, pace) = match took {
            Took::Nothing | Took::Disarm | Took::KnockedDown => return,
            Took::Bounce(pace) => {
                let current = saber.current_move;
                let mv = if current.attack() {
                    moves::bounce_for(current)
                } else {
                    current
                };
                (mv, Blocked::AttackBounce, pace)
            }
            Took::AttackBounce => (pick(self.rng, &BOUNCES), Blocked::BounceMove, Pace::Blocked),
            Took::HeavyStagger | Took::Stagger => (
                pick(self.rng, &STAGGERS),
                Blocked::ParryBroken,
                Pace::Staggered,
            ),
            Took::KnockedAside => (pick(self.rng, &ASIDE), Blocked::BounceMove, Pace::Own),
            Took::Knockaway => {
                let quad = guard(man).and_then(clash::guard_of_block);
                let mv = quad.map_or(Move::K1_T_, clash::knockaway_at);
                (mv, Blocked::BounceMove, Pace::Perfect)
            }
            Took::Parry | Took::WearyParry => {
                let Some(blocked) = guard(man) else {
                    return;
                };
                (saber.current_move, blocked, Pace::Own)
            }
        };
        let saber = &mut self.men[at].f.saber;
        saber.current_move = mv;
        saber.blocked = blocked;
        saber.duel.pace = pace;
    }

    /// `at`'s saber knocked out of its hand, up (`disarm::SPEED`), unless
    /// the disarm guard refuses it (`duel::guarded`): a lightsaber in hand,
    /// not in a lock or a scene. It loses its blocks and gains `gain` block
    /// points. Whether it was disarmed.
    pub(super) fn duel_disarm(&mut self, at: usize, gain: i32) -> bool {
        let now = self.now;
        let book = self.book;
        let hilt = self.placed[at][0].map(|blade| blade.now.muzzle);
        let cap = self.men[at].cap(book);
        let man = &mut self.men[at];
        let lightsaber = man.blade().is_some_and(|blade| blade.saber);
        if !man.saber_out() || !lightsaber || man.f.saber.lock.is_some() || man.scene {
            return false;
        }
        if duel::guarded_with_rules(&mut man.f.saber.duel, now, book) {
            return false;
        }
        let from = hilt.unwrap_or_else(|| mind::chest(&man.ps));
        let knocked = Thrown::knocked(from, [0.0, 0.0, book.duel.disarm.speed], now);
        man.f.saber.thrown = Some(knocked);
        let state = &mut man.f.saber.duel;
        state.block_held = false;
        state.aimed = false;
        state.perfect_until = 0;
        meter::shift_points(state, gain, cap);
        true
    }

    /// A thrown saber not parried by `d` under a duel mode
    /// (`docs/SABER-RULES.md` 4.7): spent, it is disarmed; else knocked
    /// aside and charged.
    pub(super) fn duel_thrown_hit(&mut self, d: usize) {
        let book = self.book;
        let [under, cost] = book.duel.block.thrown;
        if self.men[d].meter() < under {
            self.duel_disarm(d, book.duel.gains.thrown_disarm);
            return;
        }
        let cap = self.men[d].cap(book);
        meter::spend(&mut self.men[d].f, cost, cap);
        self.duel_took(d, Took::KnockedAside, None);
    }

    /// `a`'s kick landing on `d`, a saber user, under a duel mode
    /// (`docs/SABER-RULES.md` 9.2).
    ///
    /// A player absorbs the kick when holding block, walking, facing the
    /// kicker, and having `kicks::LEAST` block points or more. A player in
    /// its kick guard absorbs it too. Otherwise the kick knocks the player
    /// down, and the player then guards against the next kicks for
    /// `kicks::PLAYER_GUARD_MS`.
    ///
    /// An NPC in its kick guard absorbs the kick. An NPC that actively
    /// guards (`exchange::guards_kick`: not tired, and not swinging,
    /// bouncing or staggered) has its guard broken `kicks::GUARD_BREAK`% of
    /// the time, and otherwise absorbs the kick. Any other NPC is knocked
    /// down by the chance in `kicks::DOWN_CHANCE` (higher when it is tired),
    /// and otherwise absorbs the kick.
    ///
    /// An absorbed kick staggers the victim or makes it stumble, and drains
    /// a little. A kick that knocks the victim down switches its saber off
    /// and drains more, and an NPC then guards against the next kick. The
    /// kicker regains `gains::KICK` Stamina in every case, which is 0.
    pub(super) fn duel_kicked(&mut self, a: usize, d: usize, kick: kick::Kick) {
        let now = self.now;
        let book = self.book;
        let k = &book.duel.kicks;
        let from = self.men[a].ps.origin;
        let man = &self.men[d];
        let state = man.f.saber.duel;
        let npc = !man.keyed;
        let quick_bare = self.men[a].kit.bare && self.men[a].f.unarmed.kick_power_ms == 0;
        let mut kicked = if !npc {
            let held = state.block_held
                && !man.running()
                && duel::in_front_with_rules(man.ps.origin, man.ps.view[1], from, book)
                && i32::from(state.points) >= k.least
                && man.blade().is_some()
                && man.ps.ground.is_some();
            if held || man.f.unarmed.kick_guard_until > now {
                Kicked::Absorbed
            } else {
                Kicked::Down
            }
        } else {
            let tired = exchange::tired_with_rules(i32::from(state.points), book);
            let guards = exchange::guards_kick(man.guards(now), tired, man.f.saber.current_move);
            let kick_guard = man.f.unarmed.kick_guard_until > now;
            let rng = &mut *self.rng;
            exchange::npc_kicked_with_rules(
                kick_guard,
                guards,
                tired,
                |percent| chance(rng, percent),
                book,
            )
        };
        if quick_bare && kicked == Kicked::Down {
            kicked = Kicked::Absorbed;
        }
        let (absorbed, guard_broken) = (kicked == Kicked::Absorbed, kicked == Kicked::GuardBroken);
        let [absorbed_points, taken_points] = k.drains;
        let staggers = man.meter() > k.stagger_above;
        let stagger_guarded = quick_bare && man.f.unarmed.stagger_guard_until > now;
        if guard_broken {
            self.duel_took(d, Took::HeavyStagger, None);
        } else if absorbed {
            if !stagger_guarded {
                if quick_bare {
                    self.men[d].f.unarmed.stagger_guard_until = now + k.stagger_guard_ms;
                }
                if staggers {
                    self.duel_took(d, Took::Stagger, None);
                } else {
                    let anim = pick(self.rng, &STUMBLES);
                    let anims = &self.level.anims;
                    motion::react(&mut self.men[d].ps, anims, anim, false);
                }
            }
            if npc && chance(self.rng, k.saber_off) {
                self.men[d].f.saber.on = false;
            }
        } else {
            let kicks = &book.saber_moves.kicks;
            let man = &mut self.men[d];
            let longer = k.down_ms[usize::from(npc)];
            man.f.knock_down(now, kicks.down_ms + longer);
            man.f.saber.on = false;
            man.ps.velocity = math::scale(kick.direction, kick.push.0);
            man.ps.velocity[2] = kicks.lift;
            man.f.unarmed.kick_guard_until = now + kick_guard_ms(npc, book);
        }
        let kicker = self.men[a].id;
        let (kicked_cap, kicker_cap) = (self.men[d].cap(book), self.men[a].cap(book));
        let man = &mut self.men[d];
        let drain = if absorbed {
            absorbed_points
        } else {
            taken_points
        };
        meter::shift_points(&mut man.f.saber.duel, -drain, kicked_cap);
        man.f.last_attacker = Some((kicker, now));
        let kicker = &mut self.men[a];
        meter::earn(&mut kicker.f, book.duel.gains.kick, kicker_cap);
    }

    /// A kick under a duel mode at `d`, whose saber is not out, and so is
    /// not met by its guard (`docs/SABER-RULES.md` 9.2): whether its kick
    /// guard still keeps it on its feet. A fighter this kick knocks down
    /// guards against the next kicks from now.
    pub(super) fn duel_kick_guard(&mut self, d: usize, floors: bool) -> bool {
        let book = self.book;
        let man = &mut self.men[d];
        if man.f.unarmed.kick_guard_until > self.now {
            return true;
        }
        if floors {
            man.f.unarmed.kick_guard_until = self.now + kick_guard_ms(!man.keyed, book);
        }
        false
    }

    /// Whether a lock won with `strength` against `l` is a super break
    /// under a duel mode (`docs/SABER-RULES.md` 8.3): with executions on, a
    /// strong win and a roll under it; a master holds it to a plain break
    /// `locks::DOWNGRADE`% of the time.
    pub(super) fn duel_super_break(&mut self, l: usize, strength: i32) -> bool {
        let book = self.book;
        let dl = &book.duel.locks;
        dl.executions
            && strength > dl.strength_above
            && roll_between(self.rng, 0, dl.rolls[0]) < strength
            && !(self.men[l].is_master(book) && chance(self.rng, dl.downgrade))
    }

    /// A lock won by `w` over `l` with `strength` under a duel mode
    /// (`docs/SABER-RULES.md` 8.3): an execution of a weak loser, else a
    /// disarm tried; the loser held a while either way.
    pub(super) fn duel_lock_won(&mut self, w: usize, l: usize, strength: i32) {
        let book = self.book;
        let dl = &book.duel.locks;
        let [_, execute_roll, offence_roll, disarm_roll] = dl.rolls;
        let [weak_player, last_player, weak_npc] = dl.weak;
        let loser = &self.men[l];
        let health = loser.health();
        let weak = if loser.keyed {
            health <= weak_player
        } else {
            !loser.is_master(book) || health <= weak_npc
        };
        let executes = dl.executions
            && strength > dl.strength_above
            && weak
            && self.men[w].offence(book) > roll_between(self.rng, 1, offence_roll)
            && roll_between(self.rng, 0, execute_roll) < strength
            && (!self.men[l].keyed || health <= last_player);
        let plot = self.men[l].sheet.flags & flags::PLOT != 0;
        if executes && !plot {
            self.hits.push(Hit {
                attacker: self.men[w].id,
                target: self.men[l].id,
                source: Source::Script {
                    damage: u16::MAX,
                    damage_type: None,
                    cast: false,
                    shot: None,
                    staged: false,
                },
                point: None,
                direction: None,
            });
        } else {
            let now = self.now;
            let (winner, loser) = (&self.men[w], &self.men[l]);
            let two = matches!(loser.style(), Style::Staff | Style::Dual);
            let rage = if winner.f.force.rage_until > now {
                i32::from(winner.f.force.rage_level)
            } else {
                0
            };
            let mut odds = strength + rage;
            if two {
                odds -= dl.two_handed;
            }
            if winner.f.force.recover_until > now {
                odds -= 1;
            }
            if loser.f.force.recover_until > now {
                odds += 1;
            }
            let staff = loser.style() == Style::Staff;
            let held = staff && roll_between(self.rng, 0, 1) == 0;
            if roll_between(self.rng, 0, disarm_roll) < odds && !held {
                self.duel_disarm(l, book.duel.gains.disarmed);
            }
        }
        let loser = &mut self.men[l];
        loser.f.weapon_wait_ms = loser.ps.torso.timer + dl.stun_ms;
    }
}

/// A bolt that met `fighter` at `at` under the Advanced rules, as
/// `sabers::bolt_block` under JA's: a lit lightsaber in hand and the Jedi
/// Defense feat turn it when its shooter lies within the feat's arc
/// (`shots::in_arc`) and it has the Stamina the block takes, a player also
/// holding block. A bolt from outside the arc, to a fighter without the
/// feat or to one with too little Stamina, hits; one on a blade not blocking is
/// turned wildly for `bolts::WILD`. The shooter's way is its place, else the
/// bolt's own way reversed. Where it goes (`shots::aim`): toward the crosshair (block
/// alone), back at the shooter's head (block and attack), a creature's at
/// the shooter's chest (strayed further by `world::bolts`, `creature_fate`). Its pose by the meter left (`bolts::BANDS`). The
/// shooter's Precise Shot takes `penalty` off the deflection bonus that
/// lowers the cost.
#[cfg(feature = "probes")]
#[allow(clippy::too_many_arguments)]
pub(crate) fn bolt_block(
    player: bool,
    fighter: &mut Fighter,
    ps: &MotionState,
    sheet: &Sheet,
    bolt: &crate::combat::Missile,
    at: Vec3,
    on_blade: bool,
    shot: (Option<Vec3>, i8),
    step: (u64, u64),
    rng: &mut SimRng,
) -> Option<BoltFate> {
    bolt_block_with_rules(
        player,
        fighter,
        ps,
        sheet,
        bolt,
        at,
        on_blade,
        shot,
        step,
        rng,
        &rules::DEFAULTS,
    )
}

/// [`bolt_block`] reading a live [`rules::RuleBook`].
#[allow(clippy::too_many_arguments)]
pub(crate) fn bolt_block_with_rules(
    player: bool,
    fighter: &mut Fighter,
    ps: &MotionState,
    sheet: &Sheet,
    bolt: &crate::combat::Missile,
    at: Vec3,
    on_blade: bool,
    (shooter, penalty): (Option<Vec3>, i8),
    (now, tick): (u64, u64),
    rng: &mut SimRng,
    book: &rules::RuleBook,
) -> Option<BoltFate> {
    let kit = Kit::of_with_rules(sheet, book);
    if !bolt.blockable || !fighter.alive() || !shots::lit_lightsaber(&kit, fighter) {
        return None;
    }
    let state = fighter.saber.duel;
    let current = fighter.saber.current_move;
    let tier = kit.jedi_defense;
    let top = crate::combat::sheet::feats::JEDI_DEFENSE.len() as u8;
    let top_tier = tier >= top;
    let cap = duel::standing::cap_with_rules(sheet.level, book);
    let running = motion::anim::is_run(ps.legs.anim);
    let moving = math::flat_length(ps.velocity) > 0.0;
    let blocker = shots::Blocker {
        player,
        speeding: fighter.force.speed_until > now,
        running,
        airborne: ps.ground.is_none(),
        walking: !running && moving,
        broken: current.broken(),
        kicking: current.kick(),
        pair: fighter.saber.style == Some(Style::Dual),
        held_long: state.aimed && now >= state.aimed_at + book.duel.perfect.held_long_ms,
    };
    let aimed = player && state.aimed;
    let deflect =
        crate::world::firing::in_hand_with_rules(sheet, fighter, fighter.hand, book).deflect;
    let deflect = crate::combat::passive::deflect_after(deflect, penalty);
    let cost = shots::bolt_price_with_rules(
        shots::cost_with_rules(&blocker, aimed, book),
        tier,
        deflect,
        book,
    );
    let left = meter::meter(fighter);
    let steady = !(current.broken() || current.kick() || fighter.saber.floored())
        && !(running && blocker.speeding);
    let (forward, ..) = math::angle_vectors(ps.view);
    let to_shooter = shots::to_shooter(ps.origin, shooter, bolt.velocity);
    let covers = shots::in_arc_with_rules(tier, forward, to_shooter, book);
    let from_ahead = shots::in_arc_with_rules(top, forward, to_shooter, book);
    // Neither a player nor a creature turns a bolt with less of the bar
    // than the block takes.
    let blocking = covers && left >= cost && (!player || (state.block_held && steady));
    let back = math::sub(math::scale(at, 2.0), ps.origin);
    let toward = shooter.unwrap_or(back);
    let swinging = !current.idle();
    let way = if blocking {
        meter::spend(fighter, cost.min(left), cap);
        // A turned bolt uses the press of attack that is not yet paid for, as
        // a perfect block does, so the press costs nothing
        // (`perfect::MISS_COST`).
        if player {
            fighter.saber.duel.perfect_until = 0;
        }
        let aim = match (player, aimed, shooter) {
            (true, false, _) | (_, _, None) => shots::Aim::Crosshair {
                forward,
                back: fighter.last_command.forward < 0,
            },
            (true, true, Some(_)) => shots::Aim::Shooter { head: true },
            (false, _, Some(_)) => shots::Aim::Shooter { head: false },
        };
        shots::aim_with_rules(aim, (at, toward), left, swinging, rng, book)
    } else if on_blade && from_ahead {
        let [wild, master_wild] = book.duel.bolts.wild;
        let wild = if top_tier { master_wild } else { wild };
        meter::spend(fighter, wild.min(left), cap);
        let mut way = if player {
            forward
        } else {
            math::sub(toward, at)
        };
        math::normalize(&mut way);
        shots::aim_with_rules(
            shots::Aim::Wild { way },
            (at, toward),
            left,
            swinging,
            rng,
            book,
        )
    } else {
        return None;
    };
    if blocking && fighter.weapon_wait_ms <= 0 {
        let [aside, well] = book.duel.bolts.bands;
        let left = meter::meter(fighter);
        if left >= aside {
            fighter.saber.blocked = defence::parry_for_with_rules(ps, at, left >= well, book);
        }
    }
    fighter.record(Event {
        sequence: 0,
        tick,
        by: Some(bolt.owner),
        result: Outcome::Deflected,
        location: Location::None,
        damage: 0,
        weapon: Some(bolt.weapon.delivery),
        at: Some(Event::units(at)),
        visual: None,
        wild: !blocking,
    });
    Some(BoltFate::Turned(way))
}

/// How long a fighter knocked down by a kick guards against the next kicks
/// under a duel mode (ms): an NPC's guard, or a player's.
fn kick_guard_ms(npc: bool, book: &rules::RuleBook) -> u64 {
    if npc {
        book.duel.kicks.creature_guard_ms
    } else {
        book.duel.kicks.player_guard_ms
    }
}
