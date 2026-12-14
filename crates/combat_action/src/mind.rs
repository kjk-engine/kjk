//! Real-time combat AI pacing and troop coordination implementing
//! [`sim_world::ActionMind`].

pub mod pace;
#[cfg(feature = "probes")]
pub mod pace_probes;
mod perch;
pub mod troop;

use collision::UNIT;
use sim_core::SimId;
use sim_world::combat::Fighter;
use sim_world::combat::Missile;
use sim_world::combat::ai::{self, Mind};
use sim_world::combat::pace::{Arms, Dice, Keys, Pace, Sight, Way};
#[cfg(feature = "probes")]
use sim_world::combat::pace::{Reaction, Tier};
use sim_world::combat::weapons;
use sim_world::input::{Command, buttons, holds};
use sim_world::math::{self, Vec3};
use sim_world::mind::{ActionMind, GunSpec, MindNav, OwnMind, PerchPlan, TargetView, replan_for};
use sim_world::motion::{HALF_WIDTH, MotionState};
use sim_world::muzzle::{aim, eye};
use sim_world::saber::duel;
use sim_world::walk;

use self::pace::PaceActionExt as _;
use self::troop::TroopActionExt as _;

/// Concrete [`ActionMind`] implementation for real-time combat.
pub struct ActionMindDriver;

impl ActionMind for ActionMindDriver {
    #[inline]
    fn mark_charge(
        &self,
        fighter: &mut Fighter,
        me: SimId,
        now: u64,
        foe: Option<SimId>,
        book: &rules::RuleBook,
    ) {
        mark_charge(fighter, me, now, foe, book);
    }

    #[inline]
    fn plan_perch(
        &self,
        mind: &mut Mind,
        me: SimId,
        ps: &MotionState,
        own: &OwnMind,
        target: &TargetView<'_>,
        blow_reach: Option<f32>,
        ranged_set: bool,
        now: u64,
        swaps: &mut Vec<SimId>,
        nav: &dyn MindNav,
        book: &rules::RuleBook,
    ) -> PerchPlan {
        let facts = perch::Facts {
            weapon: match blow_reach {
                Some(reach) => ai::blow_from_with_rules(reach, book),
                None => pace::tip_with_rules(book),
            },
            ranged_set,
        };
        perch::plan((mind, me), (ps, own, target), &facts, now, swaps, nav, book)
    }

    #[inline]
    fn perch_jump(
        &self,
        mind: &mut Mind,
        ps: &MotionState,
        target: &TargetView<'_>,
        spot: Vec3,
        now: u64,
        msec: u32,
        nav: &dyn MindNav,
        book: &rules::RuleBook,
    ) -> Command {
        perch::jump((mind, ps, target), spot, (now, msec), nav, book)
    }

    #[inline]
    fn perch_push(
        &self,
        mind: &mut Mind,
        ps: &MotionState,
        own: &OwnMind,
        target: &TargetView<'_>,
        spot: Vec3,
        now: u64,
        msec: u32,
        nav: &dyn MindNav,
        book: &rules::RuleBook,
    ) -> Command {
        perch::push((mind, ps, own, target), spot, (now, msec), nav, book)
    }

    #[inline]
    fn perch_hide(
        &self,
        mind: &mut Mind,
        ps: &MotionState,
        target: &TargetView<'_>,
        now: u64,
        msec: u32,
        nav: &dyn MindNav,
        book: &rules::RuleBook,
    ) -> Command {
        perch::hide(
            (mind, ps, target),
            (now, msec),
            nav,
            &|| hide_spot(ps, target, nav, book),
            book,
        )
    }

    #[inline]
    fn shoot(
        &self,
        mind: &mut Mind,
        me: SimId,
        ps: &MotionState,
        target: &TargetView<'_>,
        gun: GunSpec,
        now: u64,
        msec: u32,
        others: &[Vec3],
        nav: &dyn MindNav,
        book: &rules::RuleBook,
    ) -> Command {
        shoot(mind, me, ps, target, gun, (now, msec), nav, others, book)
    }

    #[inline]
    fn fight(
        &self,
        mind: &mut Mind,
        me: SimId,
        ps: &MotionState,
        own: &OwnMind,
        target: &TargetView<'_>,
        aloft: PerchPlan,
        now: u64,
        msec: u32,
        missiles: &[Missile],
        nav: &dyn MindNav,
        book: &rules::RuleBook,
    ) -> Command {
        fight(
            mind,
            me,
            ps,
            own,
            (target, aloft),
            (now, msec),
            missiles,
            nav,
            book,
        )
    }

    #[inline]
    fn within_reach(
        &self,
        ps: &MotionState,
        target_ps: &MotionState,
        book: &rules::RuleBook,
    ) -> bool {
        target_in_reach(ps, target_ps, book)
    }

    #[inline]
    fn power_waited(
        &self,
        out_of_reach: bool,
        ps: &MotionState,
        own: &OwnMind,
        target_ps: Option<&MotionState>,
        now: u64,
        power_at: u64,
        book: &rules::RuleBook,
    ) -> bool {
        pace::power_allowed(
            out_of_reach,
            own.swinging,
            target_ps.is_some_and(|target_ps| target_in_reach(ps, target_ps, book)),
            now,
            power_at,
        )
    }

    #[inline]
    fn start_power(
        &self,
        pace_state: &mut Pace,
        boss: bool,
        now: u64,
        me: SimId,
        book: &rules::RuleBook,
    ) {
        pace_state.start_power_with_rules(boss, now, &mut Dice::new(now, me), book);
    }

    #[inline]
    fn fence(
        &self,
        fighter: &mut Fighter,
        ps: &MotionState,
        command: &mut Command,
        me: SimId,
        target: Option<&TargetView<'_>>,
        saber_foe: Option<f32>,
        cap: u8,
        now: u64,
        book: &rules::RuleBook,
    ) {
        let mind = Duelling {
            me,
            target,
            saber_foe,
            cap,
            now,
            book,
        };
        mind.fence(fighter, ps, command);
    }

    #[cfg(feature = "probes")]
    #[inline]
    fn pace_decide(
        &self,
        pace_state: &mut Pace,
        sight: &Sight,
        now: u64,
        dice: &mut Dice,
        clear: &dyn Fn(i8, i8) -> bool,
        book: &rules::RuleBook,
    ) -> (Way, Reaction) {
        pace_state.decide_with_rules(sight, now, dice, clear, book)
    }

    #[cfg(feature = "probes")]
    #[inline]
    fn pace_finish(
        &self,
        pace_state: &mut Pace,
        keys: Keys,
        sight: &Sight,
        reaction: Reaction,
        now: u64,
        dice: &mut Dice,
        clear: &dyn Fn(i8, i8) -> bool,
        turn: f32,
        from_foe: f32,
        book: &rules::RuleBook,
    ) -> Keys {
        pace_state.finish_with_rules(
            keys, sight, reaction, now, dice, clear, turn, from_foe, book,
        )
    }

    #[cfg(feature = "probes")]
    #[inline]
    fn bolt_headed_at(
        &self,
        missiles: &[Missile],
        shooter: SimId,
        now: u64,
        at: Vec3,
        book: &rules::RuleBook,
    ) -> bool {
        pace::bolt_headed_at_with_rules(missiles.iter(), shooter, now, at, book)
    }

    #[cfg(feature = "probes")]
    #[inline]
    fn chain_limit(&self, tier: Tier, pressing: bool, book: &rules::RuleBook) -> u8 {
        pace::chain_limit_with_rules(tier, pressing, book)
    }

    #[cfg(feature = "probes")]
    #[inline]
    fn shot_clear(
        &self,
        nav: &dyn MindNav,
        origin: Vec3,
        eye_height: f32,
        chest: Vec3,
        blaster: sim_world::combat::sheet::Blaster,
        pair: bool,
        book: &rules::RuleBook,
    ) -> bool {
        shot_clear(nav, (origin, eye_height), chest, (blaster, pair), book)
    }

    #[cfg(feature = "probes")]
    #[inline]
    fn spot_for(
        &self,
        nav: &dyn MindNav,
        ps: &MotionState,
        target: &TargetView<'_>,
        clear: &dyn Fn(Vec3) -> bool,
        others: &[Vec3],
        book: &rules::RuleBook,
    ) -> Option<Vec3> {
        spot_for(nav, ps, target, SpotChecks { clear, others }, book)
    }
}

/// The dice's salt for a meditation's wait.
const MEDITATE_SALT: u64 = 0x6d65_6469;

/// How far (units) from the spot below a target's perch a creature makes
/// the last steps to it straight, not along a route.
const LAST_STEPS: f32 = 96.0;

/// How near (units) a creature stands to the spot it strikes up from before
/// it stands still.
const STAND_AT: f32 = 4.0;

/// A number in [0, 1) from `window`, `id` and `salt`: a mind's dice.
fn pick(window: u64, id: SimId, salt: u64) -> f32 {
    sim_core::rng::hashed(window, id.0, salt.wrapping_mul(0x94D0_49BB_1331_11EB))
}

/// Keeps a fighter's two charge marks (`Duel::windup_until`, `Duel::charging`)
/// aligned with its mind's charge state.
fn mark_charge(
    fighter: &mut Fighter,
    me: SimId,
    now: u64,
    foe: Option<SimId>,
    book: &rules::RuleBook,
) {
    let pace_state = &mut fighter.mind.pace;
    if pace_state
        .charging_at()
        .is_some_and(|aimed| Some(aimed) != foe)
        || pace_state.charge_late(now)
    {
        pace_state.end_charge_with_rules(now, &mut Dice::new(now, me), book);
    }
    fighter.saber.duel.windup_until = pace_state.windup_until();
    fighter.saber.duel.charging = pace_state.charging();
}

/// A creature's saber under the Advanced rules after its mind has chosen.
struct Duelling<'a> {
    me: SimId,
    target: Option<&'a TargetView<'a>>,
    saber_foe: Option<f32>,
    cap: u8,
    now: u64,
    book: &'a rules::RuleBook,
}

impl Duelling<'_> {
    fn fence(&self, fighter: &mut Fighter, ps: &MotionState, command: &mut Command) {
        let npc = &self.book.duel.npc;
        mark_charge(
            fighter,
            self.me,
            self.now,
            self.target.map(|entry| entry.id),
            self.book,
        );
        let state = &mut fighter.saber.duel;
        let perched = fighter
            .mind
            .pace
            .target_perched_with_rules(self.now, self.book);
        let foe = self
            .target
            .filter(|entry| matches!(entry.arms, Arms::Saber { .. }) && !perched);
        let apart = foe.map(|entry| math::flat_distance(entry.ps.origin, ps.origin));
        let [blade, widths, pad, leave] = npc.stance;
        let reach = blade + widths * HALF_WIDTH + pad;
        let unblockable = duel::unblockable(fighter.saber.current_move);
        let hunting = fighter.mind.pace.hunting;
        let state_now = state.stance;
        let winding_up = state.windup_until > 0;
        state.stance = winding_up
            || !unblockable
                && !hunting
                && apart.is_some_and(|apart| {
                    if state_now {
                        apart <= reach + leave
                    } else {
                        apart <= reach
                    }
                });
        let special = fighter.mind.pace.special != 0;
        if state.stance
            && !special
            && command.forward >= 0
            && apart.is_some_and(|apart| apart <= reach)
        {
            command.forward = 0;
            command.right = 0;
        }
        let [under, gain] = npc.meditate;
        let far = self.saber_foe.is_none_or(|apart| apart >= npc.meditate_far);
        if self.target.is_none()
            && far
            && i32::from(state.points) < under
            && self.now >= state.meditate_at
        {
            duel::shift_points(state, gain, self.cap);
            let [least, most] = npc.meditate_ms;
            let roll = pick(self.now, self.me, MEDITATE_SALT);
            state.meditate_at = self.now + least + ((most - least) as f32 * roll) as u64;
        }
    }
}

/// Whether a gunner standing at `(origin, eye_height)` aiming at `chest` has
/// both line of sight from its eye and a clear bolt path from its muzzle(s).
fn shot_clear(
    nav: &dyn MindNav,
    (origin, eye_height): (Vec3, f32),
    chest: Vec3,
    (blaster, pair): (sim_world::combat::sheet::Blaster, bool),
    book: &rules::RuleBook,
) -> bool {
    let eye_pos = [origin[0], origin[1], origin[2] + eye_height];
    if !nav.sees(eye_pos, chest) {
        return false;
    }
    let spec = weapons::primary_with_rules(blaster, book);
    if spec.speed.is_none() {
        return true;
    }
    let (pitch, yaw) = aim(eye_pos, chest);
    let (forward, right, up) = math::angle_vectors([pitch, yaw, 0.0]);
    let [f, r_base, u] = spec.muzzle;
    let dist = math::length(math::sub(chest, eye_pos));
    let travel = (dist - f - HALF_WIDTH).max(0.0);
    let half = spec.half_size * UNIT;
    let hands: &[u8] = if pair { &[0, 1] } else { &[0] };
    for &hand in hands {
        let r = if hand == 1 { -r_base } else { r_base };
        let muzzle = math::add(
            math::add(math::mad(eye_pos, f, forward), math::scale(right, r)),
            math::scale(up, u),
        )
        .map(f32::round_ties_even);
        if !nav.sees(eye_pos, muzzle) {
            return false;
        }
        let end = math::mad(muzzle, travel, forward);
        if !nav.shot_trace_clear(muzzle, end, half) {
            return false;
        }
    }
    true
}

/// A gunner's command against `target`, paced by `combat_action::mind::troop`.
#[allow(clippy::too_many_arguments)]
fn shoot(
    mind: &mut Mind,
    me: SimId,
    ps: &MotionState,
    target: &TargetView<'_>,
    gun: GunSpec,
    (now, msec): (u64, u32),
    nav: &dyn MindNav,
    others: &[Vec3],
    book: &rules::RuleBook,
) -> Command {
    let gunners = &book.ai.gunners;
    let thinking = (now + u64::from(me.0) * 53) % book.ai.tempo.think_ms < u64::from(msec);
    let eye_pos = eye(ps);
    let chest = target.chest;
    let apart = math::flat_distance(target.ps.origin, ps.origin);
    let mut dice = Dice::new(now, me);
    let troop = &mut mind.troop;
    if thinking {
        troop.rate_with_rules(target.id.0, gun.ally, &mut dice, book);
        troop.sees = shot_clear(
            nav,
            (ps.origin, ps.eye_height),
            chest,
            (gun.blaster, gun.pair),
            book,
        );
        let aim = &book.ai.gunners.aim;
        let change = if troop.sees { aim.settle } else { aim.lose };
        troop.adjust_aim_with_rules(change, now, &mut dice, book);
        let [least, most] = gunners.sight_check_ms;
        if troop.spot.is_none()
            && !gun.still
            && apart <= gun.reach
            && troop::Troop::due(&mut troop.sight_check_at, now, (least, most), &mut dice)
            && !troop.sees
        {
            let clear = |at: Vec3| {
                shot_clear(
                    nav,
                    (at, ps.eye_height),
                    chest,
                    (gun.blaster, gun.pair),
                    book,
                )
            };
            troop.spot = spot_for(
                nav,
                ps,
                target,
                SpotChecks {
                    clear: &clear,
                    others,
                },
                book,
            );
        }
    }
    let crossing_link = mind.walker.is_some_and(|w| w.is_crossing_link());
    let spot_reached = gunners.spots.reached * walk::REACHED;
    let step = if crossing_link {
        let goal = mind.walker.map_or(target.ps.origin, |w| w.goal);
        Some(nav.walk_command(mind, goal, spot_reached, ps, now))
    } else {
        match mind.troop.spot {
            Some(spot) if math::flat_distance(spot, ps.origin) > spot_reached => {
                let step = nav.walk_command(mind, spot, spot_reached, ps, now);
                if mind.walker.is_some_and(|walker| walker.waypoint.is_none()) {
                    mind.troop.spot = None;
                    None
                } else {
                    Some(step)
                }
            }
            Some(_) => {
                let troop = &mut mind.troop;
                troop.spot = None;
                let [least, most] = gunners.settle_ms;
                troop.shot_at = troop.shot_at.max(now + dice.ms(least, most));
                None
            }
            None if apart > gun.reach => Some(nav.walk_command(
                mind,
                target.ps.origin,
                gun.reach * gunners.replan_share,
                ps,
                now,
            )),
            None => None,
        }
    };
    if step.is_none() {
        mind.walker = None;
    }
    let troop = &mut mind.troop;
    let (pitch, yaw) = match step {
        Some(step) if !troop.sees => (
            0.0,
            math::short_to_degrees(step.angles[1].wrapping_add(ps.view_offset[1])),
        ),
        _ => aim(eye_pos, chest),
    };
    let (pitch, yaw) = ai::turned(ps, (pitch, yaw), book.ai.tempo.gun_turn_rate, msec);
    let (forward, right) = step.map_or((0, 0), |step| walk::rebased(ps, &step, yaw));
    let mut command = Command {
        forward,
        right,
        up: step.map_or(0, |step| step.up),
        ..ai::looking(ps, pitch, yaw)
    };
    let walking_in = apart > gun.reach && troop.spot.is_none();
    let refire = weapons::primary_with_rules(gun.blaster, book).refire_ms;
    if troop.sees
        && !walking_in
        && ai::turn(ps.view[1], yaw).abs() < ai::FIRE_CONE
        && troop.fire_with_rules((gun.blaster, gun.pair), refire, now, &mut dice, book)
    {
        command.buttons |= buttons::ATTACK;
    }
    command
}

/// Muzzle clearance and ally occupancy checks for [`spot_for`].
struct SpotChecks<'a> {
    clear: &'a dyn Fn(Vec3) -> bool,
    others: &'a [Vec3],
}

/// Finds a combat spot for a gunner at `ps` against `target`.
fn spot_for(
    nav: &dyn MindNav,
    ps: &MotionState,
    target: &TargetView<'_>,
    checks: SpotChecks<'_>,
    book: &rules::RuleBook,
) -> Option<Vec3> {
    let SpotChecks { clear, others } = checks;
    let from = ps.origin;
    let ring = ring_spots(nav, from, f32::MAX, book);
    let taken = book.ai.gunners.spots.taken * 2.0 * HALF_WIDTH;
    let open = |at: &Vec3| {
        others
            .iter()
            .all(|other| math::flat_distance(*other, *at) > taken)
    };
    let spots: Vec<Vec3> = ring
        .iter()
        .copied()
        .filter(|at| math::flat_distance(*at, target.ps.origin) >= book.ai.gunners.spots.avoid)
        .filter(open)
        .collect();
    let covered = |at: &Vec3| !nav.sees(eye(target.ps), *at);
    let routed = |at: &Vec3| nav.has_route(from, *at);
    spots
        .iter()
        .find(|at| clear(**at) && covered(at) && routed(at))
        .or_else(|| spots.iter().find(|at| clear(**at) && routed(at)))
        .copied()
        .or_else(|| {
            let sidestep = book.ai.gunners.spots.rings[0] * 0.5;
            ring_at(nav, from, sidestep)
                .into_iter()
                .chain(ring)
                .filter(open)
                .find(|at| clear(*at) && routed(at))
        })
}

/// Standable spots on a 16-direction circle of radius `far` (units) round `from`.
fn ring_at(nav: &dyn MindNav, from: Vec3, far: f32) -> Vec<Vec3> {
    (0..16)
        .map(|k| {
            let (sin, cos) = math::sin_cos_deg(22.5 * k as f32);
            [from[0] + cos * far, from[1] + sin * far, from[2]]
        })
        .map(|at| nav.on_floor(at))
        .filter(|at| nav.stands(*at))
        .collect()
}

/// Standable spots on rings around `from` within `within` (units), nearest first.
fn ring_spots(nav: &dyn MindNav, from: Vec3, within: f32, book: &rules::RuleBook) -> Vec<Vec3> {
    book.ai
        .gunners
        .spots
        .rings
        .iter()
        .copied()
        .filter(|&far| far <= within)
        .flat_map(|far| ring_at(nav, from, far))
        .collect()
}

/// Finds a hiding spot for a creature at `ps` away from `target`.
fn hide_spot(
    ps: &MotionState,
    target: &TargetView<'_>,
    nav: &dyn MindNav,
    book: &rules::RuleBook,
) -> Option<Vec3> {
    let routable: Vec<Vec3> = ring_spots(nav, ps.origin, book.ai.duelling.reach.hide_within, book)
        .into_iter()
        .filter(|at| nav.has_route(ps.origin, *at))
        .collect();
    let hidden = |at: &Vec3| !nav.sees(eye(target.ps), [at[0], at[1], at[2] + ps.eye_height]);
    routable.iter().find(|at| hidden(at)).copied().or_else(|| {
        routable.iter().copied().max_by(|a, b| {
            math::flat_distance(*a, target.ps.origin)
                .total_cmp(&math::flat_distance(*b, target.ps.origin))
        })
    })
}

/// A blade wielder's command against `target`, paced by `combat_action::mind::pace`.
#[allow(clippy::too_many_arguments)]
fn fight(
    mind: &mut Mind,
    me: SimId,
    ps: &MotionState,
    own: &OwnMind,
    (target, aloft): (&TargetView<'_>, PerchPlan),
    (now, msec): (u64, u32),
    missiles: &[Missile],
    nav: &dyn MindNav,
    book: &rules::RuleBook,
) -> Command {
    let tempo = &book.ai.tempo;
    let (stand_at, atop) = (aloft.stand_at(), aloft == PerchPlan::Atop);
    let goal = stand_at.unwrap_or(target.ps.origin);
    let replan = replan_for(stand_at, book);
    if atop {
        mind.walker = None;
        mind.pace.hunting = false;
    }
    let crossing_link = mind.walker.is_some_and(|w| w.is_crossing_link());
    if crossing_link {
        mind.pace.hunting = true;
        mind.pace.keys = Keys::default();
        mind.pace
            .end_charge_with_rules(now, &mut Dice::new(now, me), book);
    }
    let thinking = (now + u64::from(me.0) * 53) % tempo.think_ms < u64::from(msec);
    if thinking && !crossing_link {
        let straight = atop || nav.straight(ps.origin, goal);
        let seen_lately = mind
            .last_seen
            .is_some_and(|(_, when)| now < when + book.ai.blades.seen_lately_ms);
        mind.pace.hunting = !straight || !seen_lately;
        if mind.pace.hunting {
            mind.pace.keys = Keys::default();
            mind.pace
                .end_charge_with_rules(now, &mut Dice::new(now, me), book);
        }
    }
    if mind.pace.hunting {
        let step = nav.walk_command(mind, goal, replan, ps, now);
        let looks = math::short_to_degrees(step.angles[1].wrapping_add(ps.view_offset[1]));
        let (pitch, yaw) = ai::turned(ps, (0.0, looks), tempo.turn_rate, msec);
        let (forward, right) = walk::rebased(ps, &step, yaw);
        return Command {
            forward,
            right,
            up: step.up,
            ..ai::looking(ps, pitch, yaw)
        };
    }
    let face = aim(eye(ps), eye(target.ps));
    let mv = own.saber_move;
    let turn_rate = if mv.attack() || mv.special() {
        tempo.swing_turn_rate
    } else if mv.bounce() || mv.broken() || mv.parry() || mv.knockaway() {
        tempo.recover_turn_rate
    } else {
        tempo.turn_rate
    };
    let (pitch, yaw) = ai::turned(ps, face, turn_rate, msec);
    if thinking {
        let sight = sight_of(ps, own, target, missiles, now, book);
        let ledge_ahead = HALF_WIDTH + book.minds.tasks.ledge_margin;
        let clear = |forward: i8, right: i8| {
            let mesh_clear = stand_at.is_some()
                || if atop {
                    nav.way_aloft(ps, forward, right)
                } else {
                    nav.way_clear(ps, forward, right)
                };
            if !mesh_clear || (forward == 0 && right == 0) {
                return mesh_clear;
            }
            let (sin, cos) = math::sin_cos_deg(ps.view[1]);
            let (f, r) = (f32::from(forward), f32::from(right));
            let way = [cos * f + sin * r, sin * f - cos * r];
            let length = math::flat_length([way[0], way[1], 0.0]);
            let ahead = [
                ps.origin[0] + way[0] / length * ledge_ahead,
                ps.origin[1] + way[1] / length * ledge_ahead,
                ps.origin[2],
            ];
            nav.ring_allows(ps.origin, target.ps.origin, ahead)
        };
        let mut dice = Dice::new(now, me);
        let (way, reaction) = mind
            .pace
            .decide_with_rules(&sight, now, &mut dice, &clear, book);
        let (forward, right) = match way {
            Way::Hold => (0, 0),
            Way::Advance | Way::Retreat => {
                let near_spot =
                    stand_at.filter(|spot| math::flat_distance(ps.origin, *spot) <= LAST_STEPS);
                let step = if mind.pace.charging() || atop {
                    walk::toward(ps, target.ps.origin)
                } else if let Some(spot) = near_spot {
                    mind.walker = None;
                    walk::toward(ps, spot)
                } else {
                    let step = nav.walk_command(mind, goal, replan, ps, now);
                    if mind.walker.is_some_and(|w| w.is_crossing_link()) {
                        mind.pace.hunting = true;
                        mind.pace.keys = Keys::default();
                        mind.pace.end_charge_with_rules(now, &mut dice, book);
                        let looks =
                            math::short_to_degrees(step.angles[1].wrapping_add(ps.view_offset[1]));
                        let (pitch, yaw) = ai::turned(ps, (0.0, looks), tempo.turn_rate, msec);
                        let (forward, right) = walk::rebased(ps, &step, yaw);
                        return Command {
                            forward,
                            right,
                            up: step.up,
                            ..ai::looking(ps, pitch, yaw)
                        };
                    }
                    step
                };
                let (forward, right) = walk::rebased(ps, &step, yaw);
                if way == Way::Retreat {
                    (forward.saturating_neg(), right.saturating_neg())
                } else {
                    (forward, right)
                }
            }
        };
        let (_, side, _) = math::angle_vectors([0.0, ps.view[1], 0.0]);
        let from_foe = math::dot(side, math::sub(target.ps.origin, [0.0, ps.view[1], 0.0]));
        let keys = Keys {
            forward,
            right,
            ..Keys::default()
        };
        let turn = ai::turn(face.1, ps.view[1]);
        mind.pace.finish_with_rules(
            keys, &sight, reaction, now, &mut dice, &clear, turn, from_foe, book,
        );
    }
    let keys = mind.pace.keys;
    let mut command = Command {
        forward: keys.forward,
        right: keys.right,
        ..ai::looking(ps, pitch, yaw)
    };
    if keys.walk {
        command.walk_with_rules(book);
    }
    command.up = if keys.up > 0 { i8::MAX } else { keys.up };
    let rising = ps.ground.is_none() && ps.velocity[2] > 0.0;
    if keys.attack && (keys.up <= 0 || rising) {
        command.buttons |= buttons::ATTACK;
    }
    if keys.alt {
        command.other_mode();
    }
    if keys.kick {
        command.holds |= holds::KICK;
    }
    if let Some(spot) = stand_at {
        let apart = math::flat_distance(ps.origin, spot);
        if apart <= STAND_AT {
            command.forward = 0;
            command.right = 0;
        } else if apart <= LAST_STEPS {
            (command.forward, command.right) = walk::rebased(ps, &walk::toward(ps, spot), yaw);
        }
    }
    command
}

/// Where the nearest grenade near `me` at `origin` lies at `now`.
fn grenade_near<'a>(
    missiles: impl IntoIterator<Item = &'a Missile>,
    me: SimId,
    origin: Vec3,
    now: u64,
    book: &rules::RuleBook,
) -> Option<Vec3> {
    let within = book.ai.choices.escapes.grenade_within_m / UNIT;
    missiles
        .into_iter()
        .filter(|missile| missile.owner != me)
        .filter(|missile| {
            missile
                .lob
                .is_some_and(|lob| lob.resting || missile.velocity_at(now)[2] <= 0.0)
        })
        .map(|missile| missile.at(now))
        .map(|at| (math::flat_distance(at, origin), at))
        .filter(|(apart, _)| *apart <= within)
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, at)| at)
}

/// Whether a target at `target_ps` is touching or in view within reach of the blade's tip.
fn target_in_reach(ps: &MotionState, target_ps: &MotionState, book: &rules::RuleBook) -> bool {
    let lead = math::mad(
        target_ps.origin,
        book.ai.blades.lead_ms / 1000.0,
        target_ps.velocity,
    );
    let toward = math::sub(lead, ps.origin);
    let gap = math::length(toward) - pace::tip_with_rules(book);
    let (pitch, yaw) = aim(ps.origin, target_ps.origin);
    let [across, up] = book.ai.blades.view;
    let in_view = ai::turn(yaw, ps.view[1]).abs() <= across && pitch.abs() <= up;
    gap <= 0.0 || (gap <= book.ai.blades.striking.in_view && in_view)
}

/// What a blade wielder at `ps` sees of `target` on a think (`pace::Sight`).
fn sight_of(
    ps: &MotionState,
    own: &OwnMind,
    target: &TargetView<'_>,
    missiles: &[Missile],
    now: u64,
    book: &rules::RuleBook,
) -> Sight {
    let speed = |velocity: Vec3| math::length(velocity);
    let unit = |mut v: Vec3| {
        math::normalize(&mut v);
        v
    };
    let lead = math::mad(
        target.ps.origin,
        book.ai.blades.lead_ms / 1000.0,
        target.ps.velocity,
    );
    let toward = math::sub(lead, ps.origin);
    let gap = math::length(toward) - pace::tip_with_rules(book);
    let toward = unit(toward);
    let (pitch, yaw) = aim(ps.origin, target.ps.origin);
    let [across, up] = book.ai.blades.view;
    let in_view = ai::turn(yaw, ps.view[1]).abs() <= across && pitch.abs() <= up;
    let me_to_it = unit(math::sub(target.ps.origin, ps.origin));
    let it_to_me = math::scale(me_to_it, -1.0);
    let closing = if speed(ps.velocity) > 1.0 {
        Some(math::dot(me_to_it, ps.velocity))
    } else if speed(target.ps.velocity) > 1.0 {
        Some(math::dot(it_to_me, target.ps.velocity))
    } else {
        None
    };
    let moving = speed(target.ps.velocity) > 1.0;
    let coming = if moving {
        math::dot(unit(target.ps.velocity), it_to_me)
    } else {
        let (ahead, ..) = math::angle_vectors(target.ps.view);
        math::dot(ahead, it_to_me)
    };
    let (ahead, ..) = math::angle_vectors(ps.view);
    let swing = own.saber_move;
    let receding = pace::moving_away_with_rules(target.ps.velocity, me_to_it, book);
    let flat = |v: Vec3| [v[0], v[1], 0.0];
    let foe_away = math::dot(flat(target.ps.velocity), flat(me_to_it));
    let foe_around = math::length(math::sub(
        flat(target.ps.velocity),
        math::scale(flat(me_to_it), foe_away),
    ));
    let (target_ahead, ..) = math::angle_vectors(target.ps.view);
    let gun_target = own.duel && matches!(target.arms, Arms::Gun { .. });
    let bolt_incoming = gun_target
        && pace::bolt_headed_at_with_rules(missiles.iter(), target.id, now, ps.origin, book);
    let aimed_at = gun_target && {
        let (forward, ..) = math::angle_vectors(target.ps.view);
        target.target == Some(own.id)
            || pace::aimed_at_with_rules(target.ps.origin, forward, ps.origin, book)
    };
    let (_, right, _) = math::angle_vectors([0.0, ps.view[1], 0.0]);
    let grenade = grenade_near(missiles.iter(), own.id, ps.origin, now, book)
        .map(|at| math::dot(right, math::sub(at, ps.origin)));
    Sight {
        foe: target.id,
        gap,
        in_view,
        closing,
        arms: target.arms,
        swinging: target.swinging,
        grounded: target.ps.ground.is_some(),
        moving,
        coming,
        facing: math::dot(ahead, toward),
        busy: own.busy,
        ally: own.ally,
        duel: own.duel,
        ranged: matches!(target.arms, Arms::Gun { .. }),
        deflects: own.deflects,
        shot_at: if aimed_at { target.shot_at } else { 0 },
        bolt_incoming,
        receding,
        blocking: target.blocking,
        tired: target.tired,
        reeling: target.reeling,
        facing_away: math::dot(target_ahead, it_to_me) < 0.0,
        special: target.special,
        foe_bounced: target.swing_bounced && target.target == Some(own.id),
        own_points: own.points,
        tier: own.tier,
        own_lock: own.locked,
        own_ducked: own.ducked,
        own_ready: own.ready,
        own_free: own.free,
        own_kicking: own.kicking,
        style: own.style,
        kata_cost: own.kata_cost,
        lunge_cost: own.lunge_cost,
        knows_push: own.knows_push,
        push_reach: own.push_reach.unwrap_or(0.0),
        aware: own.aware,
        own_swinging: own.swinging,
        other_charging: own.others_charge,
        health: own.health,
        saber_move: swing as u8,
        bounced: swing.bounce(),
        broken: swing.broken(),
        parried: swing.parry(),
        pain_until: own.pain_until,
        veteran: own.veteran,
        restrained: own.restrained,
        older: own.older,
        pool: own.pool,
        side_cost: own.side_cost,
        can_jump: own.can_jump,
        grenade,
        own_running: own.running,
        own_rolling: own.rolling,
        own_drawn: own.drawn,
        foe_away,
        foe_around,
        foe_disabled: target.stunned || target.floored,
        foe_hit_at: target
            .hit_by
            .filter(|(by, _)| *by == own.id)
            .map_or(0, |(_, at)| at),
    }
}
