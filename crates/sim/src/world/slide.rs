//! A body that a script's push slides back (`EffectForcePushed`) under
//! Classic movement (`ground_nav`), as KOTOR and KOTOR 2 move it.
//!
//! A pushed creature turns to face the one who pushed it. It slides straight
//! back along the floor at one speed, and it does not fly. The games look
//! once along the whole way as the push begins. A wall, a closed door, an
//! object, another creature or the edge of the walkable floor ends the way
//! there. A body then slides without meeting other bodies. It cannot act
//! while it slides and while it gets up.
//!
//! A slide needs no state of its own. `MotionState` keeps its velocity, the
//! time left (`hold_ms`) and the flag `motion_flags::PUSHED`, all of which
//! are in the snapshot. A slide that has just begun has the flag and no time
//! left, until `measure` finds how far its way is clear.

use super::ground_nav::{GROUND_NAV_MOVE_EPS, try_ground_step};
use crate::combat::Fighter;
use crate::combat::saber::{Getup, Hand, SaberState};
use crate::math::{self, DetFloat as _, Vec3};
use crate::motion::{Anim, MotionState, motion_flags};
use crate::walk;
use collision::{CollisionWorld, UNIT};

/// Whether a push slides the body at `ps`.
pub(super) fn sliding(ps: &MotionState) -> bool {
    ps.flags & motion_flags::PUSHED != 0
}

/// Whether the way of the slide at `ps` is still to be measured.
pub(super) fn unmeasured(ps: &MotionState) -> bool {
    sliding(ps) && ps.hold_ms == 0
}

/// Ends the slide at `ps`, if there is one, where the body is.
pub(super) fn end(ps: &mut MotionState) {
    if sliding(ps) {
        ps.flags &= !motion_flags::PUSHED;
        ps.velocity = [0.0; 3];
        ps.hold_ms = 0;
    }
}

/// Begins the slide of a living `fighter` that stands as `ps`, away from
/// `centre` (units, at the height of a body's origin). The push itself lasts
/// `pushed_ms`. A new push takes the place of an older one, and of a walk. A
/// `seated` body, which a player moves, turns apart from its camera.
///
/// A body that is already down slides too, and stays down for as long as the
/// later of the two falls says.
pub(super) fn start(
    ps: &mut MotionState,
    fighter: &mut Fighter,
    centre: Vec3,
    (now, pushed_ms): (u64, u64),
    seated: bool,
    book: &rules::RuleBook,
) {
    // A grapple finisher holds its pair where it put them (`world::grapples`).
    if !fighter.alive() || fighter.grapple.is_some() {
        return;
    }
    let push = &book.force.push.classic;
    let mut away = math::sub(ps.origin, centre);
    if math::normalize(&mut away) == 0.0 {
        away = [1.0, 0.0, 0.0];
    }
    let yaw = math::atan2_deg(-away[1], -away[0]);
    if seated {
        ps.view[1] = yaw;
    } else {
        ps.face(yaw);
    }
    let speed = push.speed_mps / UNIT;
    ps.velocity = [away[0] * speed, away[1] * speed, 0.0];
    ps.hold_ms = 0;
    ps.flags &= !(motion_flags::LAND_HOLD | motion_flags::KNOCKBACK_HOLD);
    ps.flags |= motion_flags::PUSHED;
    fighter.mind.walker = None;
    throw_down(&mut fighter.saber, now + pushed_ms + push.rise_ms, book);
}

/// Puts a fighter down, getting up until `until`, unless it is down for
/// longer already.
fn throw_down(saber: &mut SaberState, until: u64, book: &rules::RuleBook) {
    let knockdown = &book.weapons_in_hand.knockdown;
    let down_until = match saber.getup {
        _ if !saber.floored() => 0,
        Getup::Down => saber.hand_until + knockdown.lie_ms + knockdown.plain_getup_ms,
        _ => saber.hand_until,
    };
    if down_until < until {
        saber.hand = Hand::Knockdown;
        saber.getup = Getup::Plain;
        saber.hand_until = until;
    }
}

/// Where a body goes from `ps.origin` along `ps.velocity` for `ms`, and for
/// how much of that time its way is clear. It goes in pieces of half its
/// width, so that it follows the floor over slopes and steps.
fn along(
    level: &super::Level,
    world: &dyn CollisionWorld,
    ps: &MotionState,
    ms: f32,
    book: &rules::RuleBook,
) -> (Vec3, f32) {
    let speed = math::flat_length(ps.velocity);
    if speed <= 0.0 {
        return (ps.origin, 0.0);
    }
    let way = [ps.velocity[0] / speed, ps.velocity[1] / speed];
    let whole = speed * ms / 1000.0;
    let (mut at, mut gone) = (ps.origin, 0.0f32);
    while whole - gone > GROUND_NAV_MOVE_EPS {
        let piece = book.movement.body.half_width.fmin(whole - gone);
        let (to, hit) = try_ground_step(
            level,
            world,
            at,
            way[0] * piece,
            way[1] * piece,
            ps.maxs_z,
            book,
        );
        let moved = math::flat_distance(at, to);
        (at, gone) = (to, gone + moved);
        if hit.is_some() || moved <= GROUND_NAV_MOVE_EPS {
            break;
        }
    }
    (at, ms * (gone / whole).fmin(1.0))
}

/// Finds how far the way of the slide at `ps` is clear in `world`, which has
/// the level and the other bodies where they stand as the push begins. The
/// slide ends there. It ends at once when the way is blocked from the start.
pub(super) fn measure(
    level: &super::Level,
    world: &dyn CollisionWorld,
    ps: &mut MotionState,
    book: &rules::RuleBook,
) {
    let push = &book.force.push.classic;
    let whole_ms = push.distance_m / push.speed_mps * 1000.0;
    let (_, clear_ms) = along(level, world, ps, whole_ms, book);
    ps.hold_ms = clear_ms.round() as i32;
    if ps.hold_ms == 0 {
        end(ps);
    }
}

/// One step of `msec` of the slide at `ps` through `world`, which has the
/// level alone. The step that uses up the time ends the slide.
pub(super) fn step(
    level: &super::Level,
    world: &dyn CollisionWorld,
    ps: &mut MotionState,
    msec: u32,
    book: &rules::RuleBook,
) -> walk::Stepped {
    let msec = i32::try_from(msec).unwrap_or(i32::MAX);
    let (origin, _) = along(level, world, ps, ps.hold_ms.min(msec) as f32, book);
    let velocity = if ps.hold_ms > msec {
        ps.velocity
    } else {
        ps.flags &= !motion_flags::PUSHED;
        [0.0; 3]
    };
    walk::Stepped {
        origin,
        velocity,
        yaw: ps.view[1],
        legs: Anim::BOTH_STAND1,
        bumped: None,
        door: None,
        pushed: None,
        slid: false,
        pass_through: false,
    }
}
