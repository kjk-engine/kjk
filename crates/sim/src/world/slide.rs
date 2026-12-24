//! A body that a script's push slides back (`EffectForcePushed`) under
//! Classic movement (`ground_nav`), as KOTOR and KOTOR 2 move it.
//!
//! A pushed creature turns to face the one who pushed it. It slides straight
//! back along the floor at one speed, and it does not fly. It cannot act while
//! it slides and while it gets up.
//!
//! The whole way is 5 m long. The games measure it in a straight line away
//! from the one who pushed. When one of the two stands higher than the other,
//! that line slopes, and the slide goes as far as the line does seen from
//! above. That is 4.3 m at a slope of 30 degrees.
//!
//! The games look along the whole way as the push begins, and again at each
//! step of the slide. A wall, blocked floor, a closed door, an object or another
//! creature stops the creature (`blocked`). When the way leaves the walkable
//! floor where nothing stands, such as at a cliff, the creature does not slide
//! at all (`over_open_edge`). It still falls down.
//!
//! Ours looks along the whole way as the push begins too. At each step it looks
//! only for what stops a walk in the level, because a slide lasts 0.2 s.
//!
//! A slide needs no state of its own. `MotionState` keeps its velocity, the
//! time left (`hold_ms`) and the flag `motion_flags::PUSHED`, all of which
//! are in the snapshot. A slide that has just begun has the flag and no time
//! left, until `measure` finds how far its way is clear. Until then, its speed
//! is the part of the whole speed that its way along the floor is of 5 m.

use super::ground_nav::{GROUND_NAV_MOVE_EPS, floor_z_at, try_ground_step};
use crate::combat::Fighter;
use crate::combat::saber::{Getup, Hand, SaberState};
use crate::math::{self, DetFloat as _, Vec3};
use crate::motion::{self, Anim, MotionState, motion_flags};
use crate::walk;
use collision::{CollisionWorld, Contents, Extents, Shape, Trace, UNIT};

#[cfg(feature = "probes")]
pub(super) mod probes;

/// The part of a body's width that one piece of a slide is long (`along`):
/// 0.09 m. A longer piece could meet two steps of a stair at once, which
/// together are higher than a body can step up.
const PIECE: f32 = 0.125;

/// How near the centre of a push a body stands on it, seen from above (units,
/// 0.05 m). A thrown grenade bursts up to 0.01 m beside its target. The two may
/// be a step apart in height, because the floor that is drawn under a grenade
/// can lie a little lower than the walkable floor.
const ON_CENTRE: f32 = 2.0;

/// How far under the floor (metres) a face that cannot be walked on still
/// stops a slide, in both games (`blocked`).
const UNDER_FLOOR: f32 = 0.1;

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
/// `centre`, the origin of a body that stands where the push starts (units).
/// The push itself lasts `pushed_ms`. A new push takes the place of an older
/// one, and of a walk. A `seated` body, which a player moves, turns apart from
/// its camera.
///
/// The way is measured in a straight line from `centre`, so a body that is
/// higher or lower than `centre` slides less far. A body right above or below
/// it falls where it stands. A body that stands on `centre` slides the whole
/// way along +X, as in both games.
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
    let beside = math::flat_length(away);
    if beside <= ON_CENTRE && away[2].abs() <= motion::STEP_HEIGHT {
        away = [1.0, 0.0, 0.0];
    } else {
        math::normalize(&mut away);
    }
    // A body right above or below the centre has no side to turn to.
    if away[0] != 0.0 || away[1] != 0.0 {
        let yaw = math::atan2_deg(-away[1], -away[0]);
        if seated {
            ps.view[1] = yaw;
        } else {
            ps.face(yaw);
        }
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

/// What a body meets on the straight way between two origins (units) that both
/// games stop it at: a face of the walkmesh, a door or an object that cannot be
/// walked on, or another body. The games look for them within the walker's
/// radius of the way, from a little under the floor to the walker's height.
fn blocked(
    world: &dyn CollisionWorld,
    ps: &MotionState,
    [from, to]: [Vec3; 2],
    book: &rules::RuleBook,
) -> Trace {
    let radius = book.walking.walkmesh.radius_m;
    let under = book.movement.body.sole_z * UNIT - UNDER_FLOOR;
    let walker = Shape::Upright(Extents {
        mins: [-radius, -radius, under],
        maxs: [radius, radius, ps.maxs_z * UNIT],
    });
    world.sweep(
        math::scale(from, UNIT),
        math::scale(to, UNIT),
        &walker,
        Contents::NONWALK | Contents::BODY,
    )
}

/// Where a body goes from `ps.origin` along `ps.velocity` for `ms`, and for
/// how much of that time its way is clear. It goes in short pieces (`PIECE`),
/// so that it follows the floor over slopes and steps as a walk does. With
/// `looks`, it also stops at what is `blocked`. A body that something stands
/// too close to already can leave it.
fn along(
    level: &super::Level,
    world: &dyn CollisionWorld,
    ps: &MotionState,
    (ms, looks): (f32, bool),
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
        let (mut to, hit) = try_ground_step(
            level,
            world,
            at,
            way[0] * piece,
            way[1] * piece,
            ps.maxs_z,
            book,
        );
        let mut stopped = hit.is_some();
        if looks {
            let met = blocked(world, ps, [at, to], book);
            if met.fraction < 1.0 && !met.start_solid {
                to = math::scale(met.end, 1.0 / UNIT);
                stopped = true;
            }
        }
        let moved = math::flat_distance(at, to);
        (at, gone) = (to, gone + moved);
        if stopped || moved <= GROUND_NAV_MOVE_EPS {
            break;
        }
    }
    (at, ms * (gone / whole).fmin(1.0))
}

/// Whether the rest of a way leaves the walkable floor over an open edge, one
/// with nothing beside it. The rest goes on from `at` along `ps.velocity` for
/// `left` (units).
///
/// The look follows the floor alone, as the games' does, whatever stopped the
/// body at `at`. An edge is open when the way to it meets nothing that is
/// `blocked`. An area of the two games has a wall along each edge of its
/// walkable floor (`Contents::WALK_CLIP`), whether something stands there or
/// not. A level without such a wall, such as one of Jedi Academy's, has no open
/// edges.
fn over_open_edge(
    level: &super::Level,
    world: &dyn CollisionWorld,
    ps: &MotionState,
    (mut at, mut left): (Vec3, f32),
    book: &rules::RuleBook,
) -> bool {
    let speed = math::flat_length(ps.velocity);
    if speed <= 0.0 || level.nav().is_none() {
        return false;
    }
    let half = book.movement.body.half_width;
    let ahead = |at: Vec3, by: f32| math::add(at, math::scale(ps.velocity, by / speed));
    while left > GROUND_NAV_MOVE_EPS {
        let piece = (2.0 * half * PIECE).fmin(left);
        let mut to = ahead(at, piece);
        let floor = floor_z_at(level, world, to, ps.maxs_z, book);
        to[2] = floor.unwrap_or(at[2]);
        if blocked(world, ps, [at, to], book).hit() {
            return false;
        }
        if floor.is_none() {
            let wall = world.sweep(
                math::scale(at, UNIT),
                math::scale(ahead(at, half), UNIT),
                &Shape::Upright(collision::player::body_extents(book, ps.maxs_z)),
                Contents::WALK_CLIP,
            );
            return wall.hit() && wall.entity.is_none();
        }
        (at, left) = (to, left - piece);
    }
    false
}

/// Finds how far the way of the slide at `ps` is clear in `world`, which has
/// the level and the other bodies where they stand as the push begins. The
/// slide ends there. It ends at once when the way is blocked from the start,
/// and when it leads over an open edge of the floor.
pub(super) fn measure(
    level: &super::Level,
    world: &dyn CollisionWorld,
    ps: &mut MotionState,
    book: &rules::RuleBook,
) {
    let push = &book.force.push.classic;
    // How much of the whole way runs along the floor (`start`).
    let part = math::flat_length(ps.velocity) * UNIT / push.speed_mps;
    if part > 0.0 {
        ps.velocity = math::scale(ps.velocity, 1.0 / part);
    }
    let whole_ms = part * push.distance_m / push.speed_mps * 1000.0;
    let (at, clear_ms) = along(level, world, ps, (whole_ms, true), book);
    ps.hold_ms = clear_ms.round() as i32;
    let left = (whole_ms - clear_ms) / 1000.0 * push.speed_mps / UNIT;
    if ps.hold_ms == 0 || over_open_edge(level, world, ps, (at, left), book) {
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
    let ms = ps.hold_ms.min(msec) as f32;
    let (origin, _) = along(level, world, ps, (ms, false), book);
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
