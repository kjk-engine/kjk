//! Bare-handed grabs, Fortitude save checks, and grapple finishers (`Stage::CombatGrapples`).

use crate::sabers::sweep;
use crate::strikes::feat_line_with_rules;
use bevy_ecs::prelude::*;
use collision::{Contents, Extents, UNIT};
use sim_core::{SimId, SimRng};
use sim_world::combat::damage::{self, Outcome, Source, held_with_rules};
use sim_world::combat::effects;
use sim_world::combat::fighter::Event;
use sim_world::combat::items;
use sim_world::combat::sheet::{Ability, Delivery, Sheet, Weapon, feats, flags};
use sim_world::combat::strikes::punch_reach_with_rules;
use sim_world::location::Location;
use sim_world::math;
use sim_world::motion::{self, Anim, MotionState};
use sim_world::object::{Side, Standing};
use sim_world::saber::{Blocked, Move, SaberRules, blades, duel};
use sim_world::{
    Avatar, Clock, CombatLevel, FactionReputation, Fighter, Fighting, Hit, Hits, Id, Object,
    PartyLeader, Player, PlayerSheet, RuleBookRes, Rules, Stage, StageSet, Streams, chest_of,
    in_party, object_bulk, sheet_of, side_of,
};

use sim_world::combat::grab::{Grapple, behind, blade_ready, health_vs, level_toward, staggered};

/// Returns how far in JA units a victim `distance` units away may stand above or
/// below the grabber under default rules.
#[inline]
pub fn level_within(distance: f32) -> f32 {
    level_within_with_rules(distance, &rules::DEFAULTS)
}

/// [`level_within`] reading a live [`rules::RuleBook`].
#[inline]
pub fn level_within_with_rules(distance: f32, book: &rules::RuleBook) -> f32 {
    let grab = &book.duel.grab;
    let (sin, cos) = collision::trig::sin_cos_deg(grab.slope_deg);
    grab.height_units + distance * sin / cos
}

/// Returns how far apart in JA units finisher `finisher` (1 to 3) places its pair
/// under default rules.
#[inline]
pub fn gap_units(finisher: u8) -> f32 {
    gap_units_with_rules(finisher, &rules::DEFAULTS)
}

/// [`gap_units`] reading a live [`rules::RuleBook`].
#[inline]
pub fn gap_units_with_rules(finisher: u8, book: &rules::RuleBook) -> f32 {
    book.duel.grab.gap_m[usize::from(finisher.clamp(1, 3) - 1)] / UNIT
}

/// Returns the grapple finisher selected by movement keys: forward is 1, left or
/// right is 2, and back is 3.
#[inline]
pub fn keyed_finisher(forward: i8, right: i8) -> Option<u8> {
    match (forward.signum(), right.signum()) {
        (0, 0) => None,
        (-1, 0) => Some(3),
        (_, 0) => Some(1),
        _ => Some(2),
    }
}

/// Returns the grapple finisher selected by the reach-time keys, falling back
/// to the start-time key `began` and then finisher 1.
#[inline]
pub fn finisher(forward: i8, right: i8, began: u8) -> u8 {
    keyed_finisher(forward, right)
        .or((1..=3).contains(&began).then_some(began))
        .unwrap_or(1)
}

/// Registers the grapples stage system into `schedule`.
pub(crate) fn register(schedule: &mut Schedule) {
    schedule.add_systems(grapples.in_set(StageSet(Stage::CombatGrapples)));
}

/// Releases all active grapples during a combat mode switch.
pub(crate) fn on_mode_switch_cleanup(world: &mut World) {
    finish_all(world);
}

/// Computes the Fortitude save DC for a bare-handed grab by `attacker`.
#[inline]
pub fn grab_save_dc(attacker: &Sheet) -> i32 {
    10 + i32::from(attacker.level) / 2
        + attacker.modifier(Ability::Strength)
        + i32::from(attacker.feats.count(&feats::UNARMED_SPECIALIST))
}

/// Returns whether `target` resists `attacker`'s grab on a d20 roll `d20`.
#[inline]
pub fn grab_resisted_with_rules(
    d20: i64,
    attacker: &Sheet,
    target: &Sheet,
    opening: bool,
    book: &rules::RuleBook,
) -> bool {
    match d20 {
        20.. => return true,
        ..=1 => return false,
        _ => {}
    }
    let penalty = if opening {
        book.duel.grab.opening_penalty
    } else {
        0
    };
    let save = i64::from(target.save(0)) - i64::from(penalty);
    d20 + save >= i64::from(grab_save_dc(attacker))
}

/// Returns the grabber animation, victim animation, and blow timestamps for `finisher`.
fn clips(finisher: u8, book: &rules::RuleBook) -> (Anim, Anim, &[i32]) {
    let grab = &book.duel.grab;
    match finisher {
        1 => (Anim::BOTH_KYLE_PA_1, Anim::BOTH_PLAYER_PA_1, &grab.blows_1),
        2 => (Anim::BOTH_KYLE_PA_2, Anim::BOTH_PLAYER_PA_2, &grab.blows_2),
        _ => (Anim::BOTH_KYLE_PA_3, Anim::BOTH_PLAYER_PA_3, &grab.blows_3),
    }
}

/// Per-character working copy for one grapple tick.
struct Man {
    id: SimId,
    side: Side,
    beast: bool,
    personal_space: f32,
    sheet: Sheet,
    ps: MotionState,
    f: Fighter,
}

struct Step<'a> {
    level: &'a CombatLevel,
    standing: Option<Standing<'a>>,
    states: Option<Vec<u8>>,
    men: Vec<Man>,
    now: u64,
    msec: i32,
    rng: &'a mut SimRng,
    hits: &'a mut Vec<Hit>,
    rules: SaberRules,
    book: &'a rules::RuleBook,
}

/// Runs bare-handed grab attempts and active grapple finishers for one tick.
#[allow(clippy::type_complexity, clippy::too_many_arguments)]
pub fn grapples(
    clock: Res<Clock>,
    (level, rules, rulebook): (Res<CombatLevel>, Res<Rules>, Res<RuleBookRes>),
    mut hits: ResMut<Hits>,
    mut streams: ResMut<Streams>,
    (party_leader, reputation): (Res<PartyLeader>, Res<FactionReputation>),
    objects: Query<&Object>,
    mut actors: Query<(
        &Id,
        Option<&Avatar>,
        Option<&Object>,
        Option<&PlayerSheet>,
        &mut Player,
        &mut Fighting,
    )>,
) {
    let grabbing = actors.iter().any(|(.., player, fighting)| {
        fighting.0.grapple.is_some() || player.0.torso.anim == Anim::BOTH_KYLE_GRAB
    });
    if !grabbing {
        return;
    }
    let book = &rulebook.0;
    let now = clock.time_ms;
    let lent = party_leader.0;
    let mut rows: Vec<_> = actors.iter_mut().collect();
    rows.sort_by_key(|(id, ..)| id.0);
    let men = rows
        .iter()
        .map(|(id, avatar, object, sheet, player, fighting)| {
            let facts = object.and_then(|object| object.facts.as_ref());
            let sheet =
                effects::sheet_now_with_rules(sheet_of(*sheet, *object), &fighting.0, now, book);
            let mut side = side_of(id.0, *avatar, &fighting.0, &sheet);
            side.party = in_party(*avatar, &fighting.0) || lent == Some(id.0);
            Man {
                id: id.0,
                side,
                beast: facts.is_some_and(|facts| facts.strike.is_some())
                    || object_bulk(*object).is_some(),
                personal_space: facts.map_or(0.0, |facts| facts.personal_space),
                sheet,
                ps: player.0,
                f: fighting.0,
            }
        })
        .collect();
    let standing = level
        .repute
        .as_ref()
        .map(|repute| repute.with(&reputation.0));
    let mut step = Step {
        level: &level,
        standing,
        states: level.door_states(objects.iter()),
        men,
        now,
        msec: clock.msec as i32,
        rng: &mut streams.authority,
        hits: &mut hits.0,
        rules: rules.0,
        book,
    };
    step.reaches();
    step.victims();
    step.grabbers();
    for (row, man) in rows.iter_mut().zip(step.men) {
        row.4.0 = man.ps;
        row.5.0 = man.f;
    }
}

impl Step<'_> {
    fn find(&self, id: SimId) -> Option<usize> {
        self.men.binary_search_by_key(&id, |man| man.id).ok()
    }

    fn length(&self, anim: Anim) -> i32 {
        self.level.anims.get(anim).length_ms().max(0)
    }

    /// Resolves every grab whose reach moment occurs on this tick.
    fn reaches(&mut self) {
        let left = self.book.duel.grab.reach_left_ms[1];
        for g in 0..self.men.len() {
            let man = &self.men[g];
            let timer = man.ps.torso.timer;
            let reaching = man.ps.torso.anim == Anim::BOTH_KYLE_GRAB
                && timer <= left
                && timer + self.msec > left;
            if !man.f.alive() || man.f.grapple.is_some() || !reaching {
                continue;
            }
            let Some(v) = self.victim(g) else {
                self.stumble(g);
                continue;
            };
            let (grabber, victim) = (&self.men[g], &self.men[v]);
            let to_grabber = level_toward(victim.ps.origin, grabber.ps.origin);
            let flanked = behind(&victim.ps, grabber.ps.origin);
            let tired = self.rules.block_points()
                && duel::tired_with_rules(i32::from(victim.f.saber.duel.points), self.book);
            let is_staggered = staggered(&victim.f, self.now);
            if !flanked && blade_ready(&victim.f, &victim.sheet, tired, self.now, self.book) {
                self.parry_grab(g, v, to_grabber);
                continue;
            }
            let grab = &self.book.duel.grab;
            let hurt = health_vs(&victim.f, &victim.sheet, grab.hurt_below_pct).is_lt();
            let opening = is_staggered || tired || hurt || flanked;
            let d20 = i64::from(self.rng.below(self.book.interaction.checks.die)) + 1;
            if grab_resisted_with_rules(d20, &grabber.sheet, &victim.sheet, opening, self.book) {
                self.break_free(g, v);
                continue;
            }
            let flank_finisher =
                flanked && health_vs(&victim.f, &victim.sheet, grab.flank_below_pct).is_le();
            let finisher_cap = hurt || flank_finisher;
            if self.rules.block_points() {
                let cap = duel::cap_with_rules(self.men[g].sheet.level, self.book);
                duel::spend(&mut self.men[g].f, self.book.duel.grab.hold_uses, cap);
            }
            self.begin(g, v, finisher_cap);
        }
    }

    /// Resolves `v` resisting `g`'s grab with a Force push or physical shove.
    fn break_free(&mut self, g: usize, v: usize) {
        let has_force = self.men[v].sheet.force_points() > 0;
        let away = level_toward(self.men[v].ps.origin, self.men[g].ps.origin);
        if has_force {
            let anims = self.level.anims.as_ref();
            let victim = &mut self.men[v];
            if victim.f.alive() && !victim.f.saber.floored() {
                motion::react(&mut victim.ps, anims, Anim::BOTH_FORCEPUSH, true);
            }
            let grab = &self.book.duel.grab;
            let kicks = &self.book.saber_moves.kicks;
            let grabber = &mut self.men[g];
            grabber.ps.velocity = math::scale(away, grab.throw_speed);
            grabber.ps.velocity[2] = kicks.lift;
            grabber.f.knock_down(self.now, kicks.down_ms);
        } else {
            let push = self.book.duel.grab.break_push;
            self.men[g].ps.velocity = math::scale(away, push);
            self.stumble(g);
        }
    }

    /// Returns whether `g` may harm `v` with an unarmed grab.
    fn may_grab(&self, g: usize, v: usize) -> bool {
        let (grabber, victim) = (&self.men[g], &self.men[v]);
        let relation =
            damage::strike_relation(self.standing, grabber.side, grabber.f.target, victim.side);
        let source = Source::Weapon {
            weapon: Weapon::UNARMED,
            cadence_ms: self.book.combat.timing.round_ms as u32,
            share: 1000,
            area: false,
            second: None,
            sure: true,
        };
        damage::share(relation, &source, &victim.sheet, self.level.friendly_fire) > 0
    }

    /// Selects the victim for `g`'s grab, preferring the current target then nearest.
    fn victim(&self, g: usize) -> Option<usize> {
        let book = self.book;
        let grabber = &self.men[g];
        let ps = &grabber.ps;
        let reach = punch_reach_with_rules(grabber.personal_space, book);
        let (forward, ..) = math::angle_vectors([0.0, ps.view[1], 0.0]);
        let flat = |man: &Man| math::sub(man.ps.origin, ps.origin);
        let takes = |man: &Man| {
            let mut way = flat(man);
            way[2] = 0.0;
            let distance = math::normalize(&mut way);
            let f = &man.f;
            man.id != grabber.id
                && f.alive()
                && !man.beast
                && man.sheet.flags & flags::DROID == 0
                && f.grapple.is_none()
                && f.unarmed.grab_guard_until <= self.now
                && !f.saber.floored()
                && f.saber.lock.is_none()
                && man.ps.ground.is_some()
                && distance <= reach
                && (man.ps.origin[2] - ps.origin[2]).abs()
                    <= level_within_with_rules(distance, book)
                && (distance == 0.0 || math::dot(way, forward) >= book.creatures.fists.front)
        };
        let near = |at: &usize| math::flat_length(flat(&self.men[*at]));
        let found: Vec<usize> = (0..self.men.len())
            .filter(|&at| takes(&self.men[at]) && self.may_grab(g, at))
            .collect();
        let target = grabber.f.target.and_then(|target| self.find(target));
        found
            .iter()
            .copied()
            .find(|&at| Some(at) == target)
            .or_else(|| {
                found
                    .iter()
                    .copied()
                    .min_by(|a, b| near(a).total_cmp(&near(b)))
            })
    }

    /// Plays the missed-grab stumble on `g` and locks its weapon timer.
    fn stumble(&mut self, g: usize) {
        let anims = self.level.anims.as_ref();
        let man = &mut self.men[g];
        motion::react_anew(&mut man.ps, anims, Anim::BOTH_KYLE_MISS);
        man.f.weapon_wait_ms = man.ps.legs.timer.max(0);
    }

    /// Plays `v`'s blade parry against `g`'s grab and recoils `g` into a stumble.
    fn parry_grab(&mut self, g: usize, v: usize, to_grabber: [f32; 3]) {
        let anims = self.level.anims.as_ref();
        let grabber_id = self.men[g].id;
        let mid = math::scale(math::add(self.men[g].ps.origin, self.men[v].ps.origin), 0.5);
        let at = [
            mid[0].round() as i32,
            mid[1].round() as i32,
            (mid[2] + self.men[v].ps.maxs_z * 0.5).round() as i32,
        ];
        {
            let victim = &mut self.men[v];
            victim.f.saber.current_move = Move::K1_T_;
            victim.f.saber.blocked = Blocked::None;
            motion::react(&mut victim.ps, anims, Anim::BOTH_K1_S1_T_, false);
            victim.f.weapon_wait_ms = victim.ps.torso.timer.max(0);
            victim.f.combat_until = self.now + self.book.combat.timing.combat_ms;
            victim.f.record(Event {
                sequence: 0,
                tick: 0,
                by: Some(grabber_id),
                result: Outcome::Parried,
                location: Location::None,
                damage: 0,
                weapon: Some(Delivery::Unarmed),
                at: Some(at),
                visual: None,
                wild: false,
            });
        }
        self.stumble(g);
        let recoil = self.book.duel.grab.parry_push;
        let grabber = &mut self.men[g];
        grabber.ps.velocity[0] += to_grabber[0] * recoil;
        grabber.ps.velocity[1] += to_grabber[1] * recoil;
    }

    /// Starts the selected grapple finisher on grabber `g` and victim `v`.
    fn begin(&mut self, g: usize, v: usize, finisher_cap: bool) {
        let now = self.now;
        let book = self.book;
        let grabber = &self.men[g].f;
        let keys = grabber.last_command;
        let chosen = finisher(keys.forward, keys.right, grabber.grab_pick);
        let (grabber_anim, victim_anim, _) = clips(chosen, book);
        self.face(g, v);
        self.close_in(g, v, gap_units_with_rules(chosen, book));
        let anims = self.level.anims.as_ref();
        let ids = (self.men[g].id, self.men[v].id);
        for (at, anim, partner, grabber) in [
            (g, grabber_anim, ids.1, true),
            (v, victim_anim, ids.0, false),
        ] {
            let man = &mut self.men[at];
            motion::react_anew(&mut man.ps, anims, anim);
            if !grabber {
                man.ps.legs.timer += book.duel.grab.victim_extra_ms;
                man.ps.torso.timer += book.duel.grab.victim_extra_ms;
            }
            man.ps.velocity = [0.0; 3];
            let f = &mut man.f;
            f.weapon_wait_ms = man.ps.legs.timer.max(0);
            f.saber.on = false;
            f.saber.current_move = Move::NONE;
            f.unarmed.kick_charge_ms = 0;
            f.combat_until = now + book.combat.timing.combat_ms;
            f.grapple = Some(Grapple {
                partner,
                finisher: chosen,
                grabber,
                since: now,
                finisher_cap,
                ..Grapple::BLANK
            });
        }
        self.men[v].f.last_attacker = Some((ids.0, now));
    }

    /// Turns `a` and `b` horizontally to face one another.
    fn face(&mut self, a: usize, b: usize) {
        let yaw = sweep::yaw_to(self.men[a].ps.origin, self.men[b].ps.origin);
        self.men[a].ps.set_view([0.0, yaw, 0.0]);
        let back = blades::normalize_180(yaw + 180.0);
        self.men[b].ps.set_view([0.0, back, 0.0]);
    }

    /// Adjusts `g` and `v` toward `ideal` units apart along the horizontal line
    /// between them, bounded by level collision.
    fn close_in(&mut self, g: usize, v: usize, ideal: f32) {
        for (mover, other, share) in [(g, v, 0.5), (v, g, 1.0), (g, v, 1.0)] {
            let from = self.men[mover].ps.origin;
            let mut way = math::sub(self.men[other].ps.origin, from);
            way[2] = 0.0;
            let error = math::normalize(&mut way) - ideal;
            if error.abs() < 0.01 {
                continue;
            }
            let goal = math::mad(from, error * share, way);
            let extents = Extents {
                mins: [
                    -motion::HALF_WIDTH * UNIT,
                    -motion::HALF_WIDTH * UNIT,
                    motion::SOLE_Z * UNIT,
                ],
                maxs: [
                    motion::HALF_WIDTH * UNIT,
                    motion::HALF_WIDTH * UNIT,
                    self.men[mover].ps.maxs_z * UNIT,
                ],
            };
            let trace = self.level.with(self.states.as_deref(), |world| {
                world.trace(
                    math::scale(from, UNIT),
                    math::scale(goal, UNIT),
                    &extents,
                    Contents::SOLID,
                )
            });
            if !trace.start_solid && !trace.all_solid {
                self.men[mover].ps.origin = math::scale(trace.end, 1.0 / UNIT);
            }
        }
    }

    /// Advances active grapple victims through blows, throws, releases, and breaks.
    fn victims(&mut self) {
        for v in 0..self.men.len() {
            let Some(held) = self.men[v].f.grapple.filter(|held| !held.grabber) else {
                continue;
            };
            let grab = &self.book.duel.grab;
            let (grabber_anim, victim_anim, blows) = clips(held.finisher, self.book);
            let length = self.length(victim_anim) + grab.victim_extra_ms;
            let t = self.now.saturating_sub(held.since) as i32;
            let partner = self.find(held.partner);
            let broken = if held.flying {
                !self.men[v].f.alive()
            } else {
                self.broken(v, partner, t < self.length(grabber_anim))
            };
            if broken {
                self.free(v, partner);
                continue;
            }
            let mut held = held;
            while let Some(&left) = blows.get(usize::from(held.blows)) {
                if t < (length - left).max(0) {
                    break;
                }
                self.blow(v, &mut held);
            }
            let end_ms = grab.end_ms;
            let thrown = length - end_ms;
            if held.finisher == 2 && t >= grab.let_go_ms.min(thrown) {
                self.let_go(v, partner, held);
                continue;
            }
            if !held.flying && t >= thrown {
                match held.finisher {
                    1 => {
                        self.throw(v, partner, Anim::BOTH_KNOCKDOWN2);
                        self.release(v, held);
                        continue;
                    }
                    3 => {
                        self.throw(v, partner, Anim::BOTH_PLAYER_PA_3_FLY);
                        if held.dead {
                            self.limp(v, held);
                            continue;
                        }
                        held.flying = true;
                    }
                    _ => {
                        self.release(v, held);
                        continue;
                    }
                }
            }
            if held.flying {
                let flight = self.length(Anim::BOTH_PLAYER_PA_3_FLY);
                if t - thrown >= flight - end_ms {
                    self.blow(v, &mut held);
                    self.release(v, held);
                    continue;
                }
            }
            self.men[v].f.grapple = Some(held);
        }
    }

    /// Returns whether `v`'s active grapple must break on this tick.
    fn broken(&self, v: usize, partner: Option<usize>, holding: bool) -> bool {
        let victim = &self.men[v];
        if !victim.f.alive() || victim.f.saber.floored() {
            return true;
        }
        if !holding {
            return false;
        }
        let Some(p) = partner else {
            return true;
        };
        let grabber = &self.men[p];
        let ours = grabber
            .f
            .grapple
            .is_some_and(|held| held.grabber && held.partner == victim.id);
        let mut apart = math::sub(grabber.ps.origin, victim.ps.origin);
        apart[2] = 0.0;
        let chosen = victim.f.grapple.map_or(1, |held| held.finisher);
        let break_dist = self.book.duel.grab.break_dist;
        let most = gap_units_with_rules(chosen, self.book) * break_dist[1] / break_dist[0];
        !ours || !grabber.f.alive() || grabber.f.saber.floored() || math::length(apart) > most
    }

    /// Releases a broken grapple on `v` and its grabber at `partner`.
    fn free(&mut self, v: usize, partner: Option<usize>) {
        let now = self.now;
        let held = self.men[v].f.grapple;
        let victim = &mut self.men[v];
        let id = victim.id;
        victim.f.grapple = None;
        victim.f.unarmed.grab_guard_until = now + self.book.duel.grab.guard_ms;
        victim.f.weapon_wait_ms = 0;
        if victim.f.alive() {
            victim
                .f
                .saber
                .knock_down(now, self.book.saber_moves.kicks.down_ms);
        }
        if let Some(held) = held.filter(|held| held.dead) {
            self.finish(v, held);
        }
        let Some(p) = partner else {
            return;
        };
        let grabber = &mut self.men[p];
        if grabber.f.grapple.is_some_and(|held| held.partner == id) {
            grabber.f.grapple = None;
            grabber.f.weapon_wait_ms = 0;
            if grabber.f.alive() && !grabber.f.saber.floored() {
                self.stumble(p);
            }
        }
    }

    /// Emits the next assured unarmed blow of `held`'s finisher onto `v`.
    fn blow(&mut self, v: usize, held: &mut Grapple) {
        held.blows = held.blows.saturating_add(1);
        if held.dead {
            return;
        }
        let victim = &self.men[v];
        let grabber = self.find(held.partner).map(|p| &self.men[p]);
        let book = self.book;
        let weapon = grabber.map_or(Weapon::UNARMED, |grabber| {
            let (kit, line) = feat_line_with_rules(&grabber.sheet, false, book);
            let mut weapon = kit.carry_with_rules(
                line,
                held_weapon(&grabber.sheet, &grabber.f, book),
                self.level.game,
                book,
            );
            weapon.damage_bonus = weapon
                .damage_bonus
                .saturating_add(items::stim_damage(&grabber.f.pack));
            weapon
        });
        let from = grabber.map_or(victim.ps.origin, |grabber| grabber.ps.origin);
        let mut direction = math::sub(victim.ps.origin, from);
        direction[2] = 0.0;
        math::normalize(&mut direction);
        let (_, _, blows) = clips(held.finisher, book);
        let blow_count = (blows.len() + usize::from(held.finisher == 3)).max(1) as u64;
        let cap_hundredths = if held.finisher_cap {
            book.duel.grab.finisher_hundredths
        } else {
            book.duel.grab.clinch_hundredths
        };
        let cadence_ms = (book.combat.timing.round_ms * cap_hundredths.max(1) as u64
            / (100 * blow_count))
            .max(1) as u32;
        self.hits.push(Hit {
            attacker: held.partner,
            target: victim.id,
            source: Source::Weapon {
                weapon,
                cadence_ms,
                share: 1000,
                area: false,
                second: None,
                sure: true,
            },
            point: Some(math::mad(
                chest_of(&victim.ps, None),
                -motion::HALF_WIDTH,
                direction,
            )),
            direction: Some(direction),
        });
    }

    /// Throws `v` away from its grabber at `partner` into `anim`.
    fn throw(&mut self, v: usize, partner: Option<usize>, anim: Anim) {
        let from = partner.map(|p| self.men[p].ps.origin);
        let anims = self.level.anims.as_ref();
        let victim = &mut self.men[v];
        let mut away = match from {
            Some(from) => math::sub(victim.ps.origin, from),
            None => math::scale(math::angle_vectors([0.0, victim.ps.view[1], 0.0]).0, -1.0),
        };
        away[2] = 0.0;
        math::normalize(&mut away);
        let grab = &self.book.duel.grab;
        let back = grab.throw_speed;
        let [lift, tip] = grab.throw;
        let (sin, cos) = collision::trig::sin_cos_deg(tip);
        let mut velocity = math::scale(away, back * cos);
        velocity[2] = lift * sin;
        motion::react_anew(&mut victim.ps, anims, anim);
        victim.ps.velocity = velocity;
        victim.f.weapon_wait_ms = victim.ps.legs.timer.max(0);
    }

    /// Releases `v` into knockdown and schedules lethal completion if marked dead.
    fn release(&mut self, v: usize, held: Grapple) {
        let down_ms = self.book.saber_moves.kicks.down_ms;
        let guard_ms = self.book.duel.grab.guard_ms;
        let victim = &mut self.men[v];
        victim.f.grapple = None;
        victim.f.unarmed.grab_guard_until = self.now + guard_ms;
        if victim.f.alive() {
            victim.f.saber.knock_down(self.now, down_ms);
        }
        if held.dead {
            self.finish(v, held);
        }
    }

    /// Releases `v` and `partner` at the end of finisher 2.
    fn let_go(&mut self, v: usize, partner: Option<usize>, held: Grapple) {
        let id = self.men[v].id;
        if held.dead {
            self.limp(v, held);
        } else {
            let anims = self.level.anims.as_ref();
            let victim = &mut self.men[v];
            motion::react_anew(&mut victim.ps, anims, Anim::BOTH_KNOCKDOWN2);
            victim.f.weapon_wait_ms = 0;
            self.release(v, held);
        }
        if let Some(p) = partner {
            let grabber = &mut self.men[p];
            if grabber
                .f
                .grapple
                .is_some_and(|g| g.grabber && g.partner == id)
            {
                grabber.f.grapple = None;
                grabber.f.weapon_wait_ms = 0;
                grabber.ps.legs.timer = 0;
                grabber.ps.torso.timer = 0;
            }
        }
    }

    /// Releases a dead-marked victim `v` into a ragdoll fall.
    fn limp(&mut self, v: usize, held: Grapple) {
        let now = self.now;
        let victim = &mut self.men[v];
        victim.f.grapple = None;
        victim.f.unarmed.grab_guard_until = now + self.book.duel.grab.guard_ms;
        victim.f.weapon_wait_ms = 0;
        if victim.f.alive() {
            victim.f.blasted_ms = now;
        }
        self.finish(v, held);
    }

    /// Marks `v` so the hurt stage credits lethal grapple completion to `held.partner`.
    fn finish(&mut self, v: usize, held: Grapple) {
        let victim = &mut self.men[v];
        if !held.dead || !victim.f.alive() {
            return;
        }
        victim.f.finisher = Some(held.partner);
    }

    /// Clears `grapple` on grabbers whose clip has ended or who died or fell.
    fn grabbers(&mut self) {
        for g in 0..self.men.len() {
            let Some(held) = self.men[g].f.grapple.filter(|held| held.grabber) else {
                continue;
            };
            let (grabber_anim, ..) = clips(held.finisher, self.book);
            let t = self.now.saturating_sub(held.since) as i32;
            let man = &self.men[g];
            if t >= self.length(grabber_anim) || !man.f.alive() || man.f.saber.floored() {
                self.men[g].f.grapple = None;
            }
        }
    }
}

/// Finishes every active grapple during a combat mode switch.
pub fn finish_all(world: &mut World) {
    let mut actors = world.query::<(&mut Player, &mut Fighting)>();
    for (mut player, mut fighting) in actors.iter_mut(world) {
        let fighter = &mut fighting.0;
        let Some(held) = fighter.grapple.take() else {
            continue;
        };
        if !held.grabber && held.dead && fighter.alive() {
            fighter.finisher = Some(held.partner);
        }
        fighter.grab_pick = 0;
        fighter.weapon_wait_ms = 0;
        player.0.legs.timer = 0;
        player.0.torso.timer = 0;
    }
}

/// Returns the unarmed weapon `fighter` uses for a grapple blow.
fn held_weapon(sheet: &Sheet, fighter: &Fighter, book: &rules::RuleBook) -> Weapon {
    let weapon = held_with_rules(sheet, fighter, book);
    if weapon.delivery == Delivery::Unarmed {
        weapon
    } else {
        Weapon::UNARMED
    }
}

/// Deterministic checks for bare-handed grab save DC and resistance rolls.
#[cfg(feature = "probes")]
pub fn grab_probes() -> Vec<(&'static str, Result<String, String>)> {
    fn check(ok: bool, detail: impl Into<String>) -> Result<String, String> {
        let detail = detail.into();
        if ok { Ok(detail) } else { Err(detail) }
    }

    let mut grabber = Sheet::commoner();
    grabber.level = 10;
    grabber.abilities[Ability::Strength as usize] = 16;
    let dc_plain = grab_save_dc(&grabber);

    let mut specialist = grabber;
    specialist.feats.insert(feats::UNARMED_SPECIALIST[0]);
    specialist.feats.insert(feats::UNARMED_SPECIALIST[1]);
    let dc_spec = grab_save_dc(&specialist);

    let mut target = Sheet::commoner();
    target.saves[0] = 8;

    let least = |opening: bool| {
        (1..=20)
            .find(|&d20| {
                grab_resisted_with_rules(d20, &grabber, &target, opening, &rules::DEFAULTS)
            })
            .unwrap_or(21)
    };
    let plain_need = least(false);
    let open_need = least(true);

    let mut weak = Sheet::commoner();
    weak.saves[0] = -20;
    let mut tank = Sheet::commoner();
    tank.saves[0] = 50;
    let twenty = grab_resisted_with_rules(20, &specialist, &weak, true, &rules::DEFAULTS);
    let one = grab_resisted_with_rules(1, &grabber, &tank, false, &rules::DEFAULTS);

    vec![
        (
            "dc_scales_with_half_level_str_and_specialist",
            check(
                dc_plain == 18 && dc_spec == 20,
                format!("dc_plain={dc_plain} (want 18), dc_spec={dc_spec} (want 20)"),
            ),
        ),
        (
            "opening_lowers_save_by_five",
            check(
                plain_need == 10 && open_need == 15,
                format!("plain needs {plain_need} (want 10), opening needs {open_need} (want 15)"),
            ),
        ),
        (
            "natural_twenty_and_one",
            check(
                twenty && !one,
                format!("natural 20 resists: {twenty}; natural 1 resists: {one}"),
            ),
        ),
    ]
}
