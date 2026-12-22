//! What a creature does about a target that stands off the walkable floor, on
//! a crate or a piece of furniture (`pace::reach`). It never stands below the
//! target and waits. Once its target has stood there for `reach.after_ms` it
//! strikes upward if its weapon reaches the target from the floor, jumps up,
//! pushes the target off, switches to a ranged weapon, or hides.

use sim_core::SimId;
use sim_core::math::{DetFloat as _, fmin};
use sim_world::combat::ai::{self, Mind};
use sim_world::input::{Command, buttons};
use sim_world::math::{self, Vec3};
use sim_world::mind::{MindNav, OwnMind, PerchPlan as Plan, TargetView};
use sim_world::motion::{Ground, MotionState};
use sim_world::muzzle::{aim, eye};
use sim_world::step::BODY;
use sim_world::walk;

use super::pace::{self, PaceActionExt as _, Reach};

/// What a creature reads of itself when it plans against a perched target.
pub(super) struct Facts {
    /// How far its weapon reaches past its own centre (units).
    pub weapon: f32,
    /// A second weapon set holds a ranged weapon.
    pub ranged_set: bool,
}

/// Whether a body at `ps` stands on a placeable.
fn on_prop(ps: &MotionState) -> bool {
    matches!(ps.ground, Some(Ground::Entity(entity)) if entity & BODY == 0)
}

/// Whether `target` stands off the walkable floor, seen from a fighter at `from`.
fn perched(
    nav: &dyn MindNav,
    from: &MotionState,
    target: &TargetView<'_>,
    book: &rules::RuleBook,
) -> Option<bool> {
    match target.ps.ground? {
        Ground::Entity(entity) => Some(entity & BODY == 0),
        Ground::World if nav.on_mesh(target.ps.origin) => Some(false),
        Ground::World => Some(
            nav.below_perch(from.origin, target.ps.origin)
                .is_none_or(|floor| {
                    target.ps.origin[2] - floor[2] >= book.ai.duelling.reach.jump_rise
                }),
        ),
    }
}

/// Whether the fighter at `ps` stands up on the perch itself within a plain
/// jump's height of its target.
fn atop(
    nav: &dyn MindNav,
    ps: &MotionState,
    target: &TargetView<'_>,
    book: &rules::RuleBook,
) -> bool {
    let up = on_prop(ps) || (ps.ground.is_some() && !nav.on_mesh(ps.origin));
    up && (target.ps.origin[2] - ps.origin[2]).abs() <= book.ai.duelling.reach.jump_rise
}

/// The plan for this step, after noting where the target stands.
#[allow(clippy::too_many_arguments)]
pub(super) fn plan(
    (mind, me): (&mut Mind, SimId),
    (ps, own, target): (&MotionState, &OwnMind, &TargetView<'_>),
    facts: &Facts,
    now: u64,
    swaps: &mut Vec<SimId>,
    nav: &dyn MindNav,
    book: &rules::RuleBook,
) -> Plan {
    if let Some(off) = perched(nav, ps, target, book) {
        mind.pace.note_floor(!off, now);
    }
    if mind.pace.swaps_back_with_rules(now, book) {
        swaps.push(me);
        mind.pace.swapped = false;
    }
    let plan = if own.gunner || !mind.pace.target_perched_with_rules(now, book) {
        Plan::Floor
    } else {
        perch_plan(
            (mind, me),
            (ps, own, target),
            facts,
            (now, swaps),
            nav,
            book,
        )
    };
    if plan != Plan::Hide {
        mind.pace.hide_at = None;
    }
    plan
}

fn perch_plan(
    (mind, me): (&mut Mind, SimId),
    (ps, own, target): (&MotionState, &OwnMind, &TargetView<'_>),
    facts: &Facts,
    (now, swaps): (u64, &mut Vec<SimId>),
    nav: &dyn MindNav,
    book: &rules::RuleBook,
) -> Plan {
    if atop(nav, ps, target, book) {
        mind.pace.run_up = false;
        return Plan::Atop;
    }
    let spot = nav.below_perch(ps.origin, target.ps.origin);
    if let Some(spot) =
        spot.filter(|_| ps.ground.is_none() && mind.pace.run_up && now < mind.pace.jump_at)
    {
        return Plan::Jump(spot);
    }
    let gap = [Some(ps.origin), spot]
        .into_iter()
        .flatten()
        .map(|at| math::length(math::sub(target.ps.origin, at)) - facts.weapon)
        .fold(f32::MAX, fmin);
    let rise = target.ps.origin[2] - ps.origin[2];
    let how = pace::reach_with_rules(
        false,
        gap,
        rise,
        own.can_jump,
        own.has_force,
        mind.pace.jump_tries,
        book,
    );
    match (how, spot) {
        (Reach::Floor, _) => Plan::Floor,
        (Reach::Blade, _) => Plan::Strike(spot),
        (Reach::Jump | Reach::ForceJump, Some(spot)) => Plan::Jump(spot),
        (Reach::Jump | Reach::ForceJump, None) => Plan::Floor,
        (Reach::Not, spot) => match pace::fallback(own.tier, own.knows_push, facts.ranged_set) {
            pace::Fallback::Push => spot.map_or(Plan::Hide, Plan::Push),
            pace::Fallback::Ranged => {
                if !mind.pace.swapped {
                    swaps.push(me);
                    mind.pace.swapped = true;
                }
                Plan::Floor
            }
            pace::Fallback::Hide => Plan::Hide,
        },
    }
}

/// A command that only faces `target`.
fn face(ps: &MotionState, target: &TargetView<'_>, msec: u32, book: &rules::RuleBook) -> Command {
    let at = aim(eye(ps), eye(target.ps));
    let (pitch, yaw) = ai::turned(ps, at, book.ai.tempo.turn_rate, msec);
    ai::looking(ps, pitch, yaw)
}

/// A command that runs along the route to `goal`, facing the way it goes.
fn route_to(
    mind: &mut Mind,
    ps: &MotionState,
    goal: Vec3,
    (now, msec): (u64, u32),
    nav: &dyn MindNav,
    book: &rules::RuleBook,
) -> Command {
    let step = nav.walk_command(mind, goal, 1.0, ps, now);
    let looks = math::short_to_degrees(step.angles[1].wrapping_add(ps.view_offset[1]));
    let (pitch, yaw) = ai::turned(ps, (0.0, looks), book.ai.tempo.turn_rate, msec);
    let (forward, right) = walk::rebased(ps, &step, yaw);
    Command {
        forward,
        right,
        up: step.up,
        ..ai::looking(ps, pitch, yaw)
    }
}

/// How far (units) above its target's feet a creature that jumps at the perch
/// lets go of jump: it keeps rising a little after that.
const CLEARANCE: f32 = -24.0;

/// How many units a Force jump takes off farther back for each unit of the
/// perch's height above a plain jump's.
const FORCE_RUN: f32 = 1.1;

/// The share of its run speed a creature must have toward the perch to jump.
const RUNNING: f32 = 0.6;
/// Run-up multiplier on `jump_from`: how far a creature backs off for a run.
const RUN_UP: f32 = 2.5;

/// A creature that jumps at the perch at `spot`.
pub(super) fn jump(
    (mind, ps, target): (&mut Mind, &MotionState, &TargetView<'_>),
    spot: Vec3,
    (now, msec): (u64, u32),
    nav: &dyn MindNav,
    book: &rules::RuleBook,
) -> Command {
    let reach = &book.ai.duelling.reach;
    let run_up_dist = RUN_UP * reach.jump_from;
    let toward = math::sub(spot, ps.origin);
    let apart = math::flat_length(toward);
    let rise = (target.ps.origin[2] - ps.origin[2] - reach.jump_rise).fmax(0.0);
    let takeoff = reach.jump_from + FORCE_RUN * rise;
    let mut leap = face(ps, target, msec, book);
    if ps.ground.is_none() {
        mind.walker = None;
        leap.forward = i8::MAX;
        let above = ps.origin[2] > target.ps.origin[2] + CLEARANCE;
        leap.up = if ps.velocity[2] > 0.0 && !above {
            i8::MAX
        } else {
            0
        };
        return leap;
    }
    let along = math::dot(
        [ps.velocity[0], ps.velocity[1], 0.0],
        math::scale(toward, 1.0 / apart.fmax(f32::EPSILON)),
    );
    if mind.pace.run_up
        && apart >= takeoff + run_up_dist - reach.jump_from - walk::REACHED
        && now >= mind.pace.jump_at
    {
        mind.pace.run_up = false;
    }
    if !mind.pace.run_up && apart <= takeoff {
        if along >= RUNNING * ps.run_speed && mind.pace.try_jump_with_rules(now, book) {
            mind.walker = None;
            mind.pace.run_up = true;
            leap.forward = i8::MAX;
            leap.up = i8::MAX;
            return leap;
        }
        mind.pace.run_up = true;
    }
    if mind.pace.run_up {
        let away = math::scale(toward, -1.0 / apart.fmax(f32::EPSILON));
        let run_up = takeoff + run_up_dist - reach.jump_from;
        let back = math::mad(spot, run_up, [away[0], away[1], 0.0]);
        if apart >= run_up - walk::REACHED {
            mind.walker = None;
            return leap;
        }
        return route_to(mind, ps, back, (now, msec), nav, book);
    }
    route_to(mind, ps, spot, (now, msec), nav, book)
}

/// A creature walking toward the spot below its target's perch pushes the
/// target off it.
pub(super) fn push(
    (mind, ps, own, target): (&mut Mind, &MotionState, &OwnMind, &TargetView<'_>),
    spot: Vec3,
    (now, msec): (u64, u32),
    nav: &dyn MindNav,
    book: &rules::RuleBook,
) -> Command {
    let arrived = math::flat_distance(ps.origin, spot) <= walk::REACHED;
    let mut command = if arrived {
        mind.walker = None;
        face(ps, target, msec, book)
    } else {
        route_to(mind, ps, spot, (now, msec), nav, book)
    };
    command.angles[0] = face(ps, target, msec, book).angles[0];
    let at = aim(eye(ps), eye(target.ps));
    let facing = book.minds.powers.throw_facing;
    let aligned =
        ai::turn(at.1, ps.view[1]).abs() <= facing && ai::turn(at.0, ps.view[0]).abs() <= facing;
    let dist = math::length(math::sub(target.ps.origin, ps.origin));
    let in_reach = own
        .push_reach
        .is_some_and(|reach| dist <= if arrived { reach } else { 0.5 * reach });
    let clear = arrived || nav.sees_static(eye(ps), eye(target.ps));
    if clear && aligned && in_reach && now >= mind.pace.power_at {
        mind.pace.push_now = true;
        mind.pace.push_waits = true;
    }
    command
}

/// A creature that hides from an unreachable perched target.
pub(super) fn hide(
    (mind, ps, target): (&mut Mind, &MotionState, &TargetView<'_>),
    (now, msec): (u64, u32),
    nav: &dyn MindNav,
    choose: &dyn Fn() -> Option<Vec3>,
    book: &rules::RuleBook,
) -> Command {
    if mind.pace.hide_at.is_none() || now >= mind.pace.look_at {
        mind.pace.look_at = now + book.ai.duelling.reach.look_ms;
        mind.pace.hide_at = choose().or(mind.pace.hide_at);
    }
    let mut command = match mind.pace.hide_at {
        Some(spot) if math::flat_distance(ps.origin, spot) > walk::REACHED => {
            route_to(mind, ps, spot, (now, msec), nav, book)
        }
        _ => {
            mind.walker = None;
            face(ps, target, msec, book)
        }
    };
    command.buttons &= !buttons::ATTACK;
    command
}
