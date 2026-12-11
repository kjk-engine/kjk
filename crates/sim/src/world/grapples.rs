//! Grabs with bare hands and the grapple finishers (`combat::grab`), after
//! the strikes and before the hurts, on the authority and in replays: every
//! roll is the server's.
//!
//! A grab plays `BOTH_KYLE_GRAB` (`motion::Move::duel_grab`). When
//! `grab::REACH_LEFT_MS[1]` of it are left (JA's `G_GrabClient`), it reaches
//! for the victim: a living humanoid in front of the grabber within a
//! punch's reach (`strikes::punch_reach`), standing on the ground at the
//! grabber's height (on a slope, as much higher or lower as the slope
//! rises between them: `level_within`), not a beast or a droid, not knocked down, not in a
//! saber lock, not in a grab already, and one the grabber may harm
//! (`damage::strike_relation` and `damage::share`: no plot NPCs, no neutral
//! outsiders the player or companion cannot harm, and with friendly fire off
//! no party members or faction friends). The grabber's target comes first,
//! else the nearest. The grab's roll (`grab_roll`) decides. A miss, or no
//! one to grab, plays `BOTH_KYLE_MISS`, and the grabber cannot act until it
//! ends.
//!
//! A grab that holds picks the finisher from the grabber's movement keys:
//! forward the first, left or right the second, back the third. The key
//! held as the grab reaches picks it. Without one, the key held as the grab
//! began picks it (`Fighter::grab_pick`), and without either the first
//! plays.
//! Both turn to face each other, and they are moved to stand the finisher's
//! gap apart (`grab::GAP_M`) along the line between them, as JA moves its
//! pair (wp_saber.cpp:3517-3564): the grabber half the error, then the
//! victim the rest, then the grabber whatever the victim could not move,
//! each only as far as its box goes through the level. Both clips start on
//! the same step, the victim's held `grab::VICTIM_EXTRA_MS` longer, and the
//! weapon timers of both hold them, as JA's do.
//!
//! Each blow lands when the victim's clip has its moment left
//! (`grab::BLOWS_1` to `BLOWS_3`): one unarmed hit of the grabber's, with
//! its feat line, that always hits (`Source::Weapon::sure`). A blow that
//! would kill the victim leaves it at 1 hit point and marks it
//! (`damage::apply`); the blows after it deal nothing, and it dies when the
//! finisher lets it go.
//!
//! The first finisher lets the victim go with `grab::END_MS` of its clip
//! left. It throws the victim back (`grab::THROW_SPEED`) into
//! `BOTH_KNOCKDOWN2`, knocked down for `kick::DOWN_MS`. The third throws it
//! the same way into `BOTH_PLAYER_PA_3_FLY`, and a last blow lands as the
//! flight ends, when it is knocked down. A victim that a blow already marked
//! to die dies as the third finisher throws it, and flies limp as a ragdoll. The second lets go
//! `grab::LET_GO_MS` in, when the grabber's hands leave the victim's foot.
//! If a blow marked the victim to die, it dies then and falls limp from the
//! pose it is in; otherwise it is let go into `BOTH_KNOCKDOWN2` and knocked
//! down, never playing the rest of its clip. The grabber stands
//! when its own clip ends, or when the second finisher lets go.
//!
//! A finisher holds its pair until it lets them go. No one else knocks
//! either of them down meanwhile (`Fighter::knock_down`), and no kick, Force
//! push or script's push moves them. A script's queued actions for either of
//! them, an animation or a conversation, wait until the finisher lets go
//! (the script queue's `advance`), and the view draws no other animation over the
//! finisher's clips. The grab still breaks when the grabber dies before its
//! clip ends, when a script's death kills the victim, and when something
//! else moves the two apart by more than JA's break distance for their gap
//! (`grab::BREAK_DIST`). Both are then let go, and the victim falls. A
//! victim a blow marked to die dies then too. Any other blow that would kill a held victim, a third
//! character's too, only marks it (`damage::apply`), and the death is
//! credited to the grabber's finisher when it lets the victim go.

use bevy_ecs::prelude::*;
use collision::{Contents, Extents, UNIT};

use super::{
    Avatar, Clock, Fighting, Hit, Hits, Id, Object, Player, PlayerSheet, Static, Streams,
    door_states, held_with_rules, in_party, object_bulk, sheet_of, side_of, strikes,
};
use crate::combat::damage::{self, Source};
use crate::combat::grab::{Grapple, grab_resisted_with_rules};
use crate::combat::saber::duel::{exchange, meter, standing};
use crate::combat::saber::{Kit, Move, SaberRules, blades, sweep};
use crate::combat::sheet::{Delivery, Sheet, flags};
use crate::combat::{Fighter, Weapon, effects, items, mind};
use crate::math;
use crate::motion::{self, Anim, MotionState};
use crate::rng::SimRng;
use crate::snapshot::SimId;

/// Finisher `finisher`'s clips (1 to 3), the grabber's and the victim's,
/// and when its blows land (ms of the victim's clip left).
fn clips(finisher: u8, book: &rules::RuleBook) -> (Anim, Anim, &[i32]) {
    let grab = &book.duel.grab;
    match finisher {
        1 => (Anim::BOTH_KYLE_PA_1, Anim::BOTH_PLAYER_PA_1, &grab.blows_1),
        2 => (Anim::BOTH_KYLE_PA_2, Anim::BOTH_PLAYER_PA_2, &grab.blows_2),
        _ => (Anim::BOTH_KYLE_PA_3, Anim::BOTH_PLAYER_PA_3, &grab.blows_3),
    }
}

/// The finisher a movement key picks: forward the first, left or right the
/// second, back the third. None without a key.
pub(crate) fn keyed_finisher(forward: i8, right: i8) -> Option<u8> {
    match (forward.signum(), right.signum()) {
        (0, 0) => None,
        (-1, 0) => Some(3),
        (_, 0) => Some(1),
        _ => Some(2),
    }
}

/// The finisher a grab plays: the one the key held as it reaches picks
/// (`forward`, `right`), else the one the key held as it began picked
/// (`began`, `Fighter::grab_pick`, 0 for none), else the first.
pub(crate) fn finisher(forward: i8, right: i8, began: u8) -> u8 {
    keyed_finisher(forward, right)
        .or((1..=3).contains(&began).then_some(began))
        .unwrap_or(1)
}

/// How far (units) a victim `distance` units away may stand above or below
/// the grabber: JA's `grab::HEIGHT_UNITS`, plus what a slope of
/// `grab::SLOPE_DEG` rises over that distance, so a grab works on KOTOR's
/// hills as on JA's flat floors.
#[cfg_attr(not(feature = "probes"), allow(dead_code))]
pub(crate) fn level_within(distance: f32) -> f32 {
    level_within_with_rules(distance, &rules::DEFAULTS)
}

/// [`level_within`] reading a live [`rules::RuleBook`].
pub(crate) fn level_within_with_rules(distance: f32, book: &rules::RuleBook) -> f32 {
    let grab = &book.duel.grab;
    let (sin, cos) = collision::trig::sin_cos_deg(grab.slope_deg);
    grab.height_units + distance * sin / cos
}

/// How far apart (units) the finisher `finisher` (1 to 3) stands its pair.
#[cfg_attr(not(feature = "probes"), allow(dead_code))]
pub fn gap_units(finisher: u8) -> f32 {
    gap_units_with_rules(finisher, &rules::DEFAULTS)
}

/// [`gap_units`] reading a live [`rules::RuleBook`].
pub fn gap_units_with_rules(finisher: u8, book: &rules::RuleBook) -> f32 {
    book.duel.grab.gap_m[usize::from(finisher.clamp(1, 3) - 1)] / UNIT
}

/// A character as the grabs see it, copied out for the step and written
/// back at its end.
struct Man {
    id: SimId,
    side: crate::module::Side,
    /// A beast's own strike or a model JA does not pose (`module::Bulk`):
    /// not a humanoid, never grabbed.
    beast: bool,
    personal_space: f32,
    sheet: Sheet,
    ps: MotionState,
    f: Fighter,
}

struct Step<'a> {
    level: &'a crate::Level,
    standing: Option<crate::module::Standing<'a>>,
    states: Option<Vec<u8>>,
    men: Vec<Man>,
    now: u64,
    msec: i32,
    rng: &'a mut SimRng,
    hits: &'a mut Vec<Hit>,
    rules: SaberRules,
    book: &'a rules::RuleBook,
}

/// The grapples system (see the module documentation).
#[allow(clippy::type_complexity, clippy::too_many_arguments)]
pub(super) fn grapples(
    clock: Res<Clock>,
    (level, rules, rulebook): (Res<Static>, Res<super::Rules>, Res<super::RuleBookRes>),
    mut hits: ResMut<Hits>,
    mut streams: ResMut<Streams>,
    scripts: Res<super::scripts::Scripts>,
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
    // Nothing to do while no one grabs or is held.
    let grabbing = actors.iter().any(|(.., player, fighting)| {
        fighting.0.grapple.is_some() || player.0.torso.anim == Anim::BOTH_KYLE_GRAB
    });
    if !grabbing {
        return;
    }
    let book = &rulebook.0;
    let now = clock.time_ms;
    let lent = super::lent(&scripts.state.party);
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
        .0
        .module
        .as_ref()
        .map(|module| module.repute.with(&scripts.state.reputation));
    let mut step = Step {
        level: &level.0,
        standing,
        states: door_states(&level.0, &objects),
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

    /// Each grab whose reach comes this step: ready-blade parry, Fortitude
    /// save with openings, break-free counter, or hold.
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
                && exchange::tired_with_rules(i32::from(victim.f.saber.duel.points), self.book);
            let staggered = staggered(&victim.f, self.now);
            if !flanked && blade_ready(&victim.f, &victim.sheet, tired, self.now, self.book) {
                self.parry_grab(g, v, to_grabber);
                continue;
            }
            let grab = &self.book.duel.grab;
            let hurt = health_vs(&victim.f, &victim.sheet, grab.hurt_below_pct).is_lt();
            let opening = staggered || tired || hurt || flanked;
            let d20 = i64::from(self.rng.below(self.book.interaction.checks.die)) + 1;
            if grab_resisted_with_rules(d20, &grabber.sheet, &victim.sheet, opening, self.book) {
                self.break_free(g, v);
                continue;
            }
            let flank_finisher =
                flanked && health_vs(&victim.f, &victim.sheet, grab.flank_below_pct).is_le();
            let finisher_cap = hurt || flank_finisher;
            if self.rules.block_points() {
                let cap = standing::cap_with_rules(self.men[g].sheet.level, self.book);
                meter::grab_held_with_rules(&mut self.men[g].f, cap, self.book);
            }
            self.begin(g, v, finisher_cap);
        }
    }

    /// `v` made its Fortitude save against `g`'s grab: a Force user pushes
    /// `g` back and down (`BOTH_FORCEPUSH`); anyone else shoves `g` away into
    /// a stumble.
    fn break_free(&mut self, g: usize, v: usize) {
        let has_force = self.men[v].sheet.force_points() > 0;
        let away = level_toward(self.men[v].ps.origin, self.men[g].ps.origin);
        if has_force {
            let anims = &self.level.anims;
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

    /// Whether `g` may harm `v` with an unarmed grab (`damage::strike_relation`
    /// and `damage::share`): refuses plot NPCs, neutral outsiders, and friends
    /// spared by friendly fire.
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

    /// Whom `g`'s grab takes, if anyone (see the module documentation).
    fn victim(&self, g: usize) -> Option<usize> {
        let book = self.book;
        let grabber = &self.men[g];
        let ps = &grabber.ps;
        let reach = strikes::punch_reach_with_rules(grabber.personal_space, book);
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

    /// `g`'s grab missed: the stumble plays, and it cannot act until it ends.
    fn stumble(&mut self, g: usize) {
        let anims = &self.level.anims;
        let man = &mut self.men[g];
        motion::react_anew(&mut man.ps, anims, Anim::BOTH_KYLE_MISS);
        man.f.weapon_wait_ms = man.ps.legs.timer.max(0);
    }

    /// `v`'s ready blade parries `g`'s grab: `v` sweeps a knockaway blade
    /// parry (`Move::K1_T_` / `BOTH_K1_S1_T_`) with a parry spark event, and
    /// `g` recoils backward into the stumble.
    fn parry_grab(&mut self, g: usize, v: usize, to_grabber: [f32; 3]) {
        use crate::combat::fighter::{Event, Location, Outcome};
        let anims = &self.level.anims;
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
            victim.f.saber.blocked = crate::combat::saber::Blocked::None;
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

    /// `g` holds `v`: the finisher its keys pick (`finisher`) begins on
    /// both.
    fn begin(&mut self, g: usize, v: usize, finisher_cap: bool) {
        let now = self.now;
        let book = self.book;
        let grabber = &self.men[g].f;
        let keys = grabber.last_command;
        let finisher = finisher(keys.forward, keys.right, grabber.grab_pick);
        let (grabber_anim, victim_anim, _) = clips(finisher, book);
        self.face(g, v);
        self.close_in(g, v, gap_units_with_rules(finisher, book));
        let anims = &self.level.anims;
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
            // JA puts both blades out as the pair is placed
            // (wp_saber.cpp:3168-3169).
            f.saber.on = false;
            f.saber.current_move = Move::NONE;
            // A kick charged as the grab began is dropped with it.
            f.unarmed.kick_charge_ms = 0;
            f.combat_until = now + book.combat.timing.combat_ms;
            f.grapple = Some(Grapple {
                partner,
                finisher,
                grabber,
                since: now,
                finisher_cap,
                ..Grapple::BLANK
            });
        }
        self.men[v].f.last_attacker = Some((ids.0, now));
    }

    /// `a` looks straight at `b` (level), and `b` straight back.
    fn face(&mut self, a: usize, b: usize) {
        let yaw = sweep::yaw_to(self.men[a].ps.origin, self.men[b].ps.origin);
        self.men[a].ps.set_view([0.0, yaw, 0.0]);
        let back = blades::normalize_180(yaw + 180.0);
        self.men[b].ps.set_view([0.0, back, 0.0]);
    }

    /// Brings `g` and `v` to `ideal` units apart along the line between
    /// them: `g` takes half the error, `v` the rest, then `g` what `v`
    /// could not take. Each moves only as far as its box goes through the
    /// level, and not at all from inside a solid.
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

    /// Each victim in a grab: its blows, its release, or a break.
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
            // The second lets go as the grabber's hands leave the foot.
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
                        // A victim a blow marked to die dies as it is thrown,
                        // and flies limp.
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

    /// Whether `v`'s grab breaks (see the module documentation), its
    /// grabber at `partner` still in its clip when `holding`.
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
        let finisher = victim.f.grapple.map_or(1, |held| held.finisher);
        let break_dist = self.book.duel.grab.break_dist;
        let most = gap_units_with_rules(finisher, self.book) * break_dist[1] / break_dist[0];
        !ours || !grabber.f.alive() || grabber.f.saber.floored() || math::length(apart) > most
    }

    /// The grab on `v` broken: both let go, the victim knocked down, the
    /// grabber (at `partner`) stumbling if its clip had a way to go.
    /// A victim a blow marked to die (`Grapple::dead`) dies now.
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

    /// The next blow of `held`'s finisher lands on `v`: one sure unarmed
    /// hit of its grabber's, nothing once the victim is marked to die.
    fn blow(&mut self, v: usize, held: &mut Grapple) {
        held.blows = held.blows.saturating_add(1);
        if held.dead {
            return;
        }
        let victim = &self.men[v];
        let grabber = self.find(held.partner).map(|p| &self.men[p]);
        let book = self.book;
        let weapon = grabber.map_or(Weapon::UNARMED, |grabber| {
            let (kit, line) = strikes::feat_line_with_rules(&grabber.sheet, false, book);
            let mut weapon = kit.carry_with_rules(
                line,
                held_weapon(&grabber.sheet, &grabber.f, book),
                self.level.game(),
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
                mind::chest_of(&victim.ps, None),
                -motion::HALF_WIDTH,
                direction,
            )),
            direction: Some(direction),
        });
    }

    /// `v` thrown away from its grabber (at `partner`) into `anim`, as
    /// JA's `G_Throw` throws it (`grab::THROW`).
    fn throw(&mut self, v: usize, partner: Option<usize>, anim: Anim) {
        let from = partner.map(|p| self.men[p].ps.origin);
        let anims = &self.level.anims;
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

    /// The finisher lets `v` go: knocked down, and killed now if a blow
    /// marked it (`held.dead`).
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

    /// The second finisher lets `v` go when the grabber's hands leave the
    /// foot: if a blow marked `v` to die (`held.dead`), it dies and falls limp
    /// (`Fighter::blasted_ms`); otherwise it enters knockdown
    /// (`Anim::BOTH_KNOCKDOWN2`) rather than continuing its stand-up clip. Its
    /// grabber (at `partner`) stands free, its clip let go too.
    fn let_go(&mut self, v: usize, partner: Option<usize>, held: Grapple) {
        let id = self.men[v].id;
        if held.dead {
            self.limp(v, held);
        } else {
            let anims = &self.level.anims;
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

    /// The victim at `v`, marked to die by a blow while held, is let go and
    /// falls limp from the pose it is in (`Fighter::blasted_ms`: the view's
    /// ragdoll), the rest of its clip never played.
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

    /// The victim at `v`, marked to die by a blow while held (`held.dead`),
    /// dies: what it has left (1 HP, `damage::apply`) is taken by the
    /// grabber's finisher in `harm::hurt`.
    fn finish(&mut self, v: usize, held: Grapple) {
        let victim = &mut self.men[v];
        if !held.dead || !victim.f.alive() {
            return;
        }
        victim.f.finisher = Some(held.partner);
    }

    /// Each grabber whose clip has ended stands free; one knocked down or
    /// dead lets go.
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

/// Finishes every grapple under way during a mode switch (`modes::transition`,
/// step 3): for each victim marked to die (`held.dead`), stores the grabber's
/// id in `Fighter::finisher` so the next `HitHurt` stage finishes it, then
/// releases both sides cleanly.
pub(crate) fn finish_all(world: &mut World) {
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

/// What `fighter` strikes with by `sheet`: its fists, or a creature's own
/// unarmed weapon.
fn held_weapon(sheet: &Sheet, fighter: &Fighter, book: &rules::RuleBook) -> Weapon {
    let weapon = held_with_rules(sheet, fighter, book);
    if weapon.delivery == Delivery::Unarmed {
        weapon
    } else {
        Weapon::UNARMED
    }
}

/// The level direction from `from` toward `to`.
fn level_toward(from: math::Vec3, to: math::Vec3) -> math::Vec3 {
    let mut toward = math::sub(to, from);
    toward[2] = 0.0;
    math::normalize(&mut toward);
    toward
}

/// Whether `from` stands behind a body (`ps`, by the way it faces): a grab
/// from there is never parried, and finds an opening.
pub(super) fn behind(ps: &MotionState, from: math::Vec3) -> bool {
    let (forward, ..) = math::angle_vectors([0.0, ps.view[1], 0.0]);
    math::dot(level_toward(ps.origin, from), forward) < 0.0
}

/// Whether `f` reels: a broken swing, or in pain.
fn staggered(f: &Fighter, now: u64) -> bool {
    f.saber.current_move.broken() || f.pain_until > now
}

/// Whether `f` (with `sheet`) parries a grab from in front with a ready
/// blade: a lit lightsaber or another blade in its hand, not thrown, while
/// it is not `tired`, reeling or swinging (`Step::parry_grab`). A mind does
/// not grab one that would (`minds::grab_if_hurt`).
pub(super) fn blade_ready(
    f: &Fighter,
    sheet: &Sheet,
    tired: bool,
    now: u64,
    book: &rules::RuleBook,
) -> bool {
    let blade = Kit::of_with_rules(sheet, book).blade(f.hand);
    blade.is_some_and(|blade| !blade.saber || f.saber.on)
        && f.saber.thrown.is_none()
        && !tired
        && !staggered(f, now)
        && !f.saber.current_move.attack()
}

/// How `f`'s health compares with `pct`% of its maximum (`sheet`).
pub(super) fn health_vs(f: &Fighter, sheet: &Sheet, pct: i32) -> std::cmp::Ordering {
    // `hp` is in hundredths of a point, the maximum in whole points.
    (i64::from(f.hp) * 100).cmp(&(i64::from(sheet.max_hp) * 100 * i64::from(pct)))
}
