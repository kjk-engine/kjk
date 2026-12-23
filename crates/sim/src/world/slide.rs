//! A body that a script's push slides back (`EffectForcePushed`) under
//! Classic movement (`ground_nav`), as KOTOR and KOTOR 2 move it.
//!
//! A pushed creature turns to face the one who pushed it. It slides straight
//! back along the floor at one speed, and it does not fly. It cannot act while
//! it slides and while it gets up.
//!
//! The games look along the whole way as the push begins, and again at each
//! step of the slide. A wall, a closed door, an object, another creature or
//! the edge of the walkable floor stops the creature. Ours looks for walls,
//! doors and the edge of the floor at each step too. It looks for objects and
//! other bodies only as the push begins, because a slide lasts 0.2 s.
//!
//! The games take a creature that stands higher or lower than the one who
//! pushed it less far. Ours always takes it the whole way (`start`).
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

#[cfg(feature = "probes")]
pub(super) mod probes;

/// The part of a body's width that one piece of a slide is long (`along`):
/// 0.09 m. A longer piece could meet two steps of a stair at once, which
/// together are higher than a body can step up.
const PIECE: f32 = 0.125;

/// How near the centre of a push a body stands on it (units, 0.05 m). A thrown
/// grenade bursts up to 0.01 m beside its target.
const ON_CENTRE: f32 = 2.0;

/// Whether a push slides the body at `ps`.
pub(super) fn sliding(ps: &MotionState) -> bool {
    ps.flags & motion_flags::PUSHED != 0
}

/// Whether a push keeps `fighter`, which stands as `ps`, from walking: it
/// slides, lies on the floor or gets up. Only for Classic movement.
pub(super) fn helpless(ps: &MotionState, fighter: &Fighter) -> bool {
    sliding(ps) || fighter.saber.floored()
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
/// `centre` (units). The push itself lasts `pushed_ms`. A new push takes the
/// place of an older one, and of a walk. A `seated` body, which a player
/// moves, turns apart from its camera.
///
/// The height of `centre` does not matter. A body that stands on `centre`
/// slides along +X, as in both games.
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
    away[2] = 0.0;
    if math::normalize(&mut away) <= ON_CENTRE {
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
    knock_down(&mut fighter.saber, now + pushed_ms + push.rise_ms, book);
}

/// Puts a fighter down, getting up until `until`, unless it is down for
/// longer already.
fn knock_down(saber: &mut SaberState, until: u64, book: &rules::RuleBook) {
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
/// how much of that time its way is clear. It goes in short pieces (`PIECE`),
/// so that it follows the floor over slopes and steps as a walk does.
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
    let longest = 2.0 * book.movement.body.half_width * PIECE;
    let (mut at, mut gone) = (ps.origin, 0.0f32);
    while whole - gone > GROUND_NAV_MOVE_EPS {
        let piece = longest.fmin(whole - gone);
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
