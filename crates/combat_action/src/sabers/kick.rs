//! Kicks: the staff's kicks, the roll get-ups that kick on the way up, and
//! the hilt bash. While one plays inside its window it strikes along a flat
//! direction taken from the view (ahead, behind, to a side; the spin kick
//! sweeps round in slices, the back-and-front kick turns half way, the
//! split strikes to each side on alternate frames), with a reach and the
//! toss's push. Whether a kick floors the one it hits is decided here too.

use sim_core::math::DetFloat as _;
use sim_world::math::{self, Vec3};
use sim_world::motion::is_knockdown;
use sim_world::motion::{Anim, AnimTable, MotionState};

use super::power;

use Anim::*;
use rules::saber_moves::kicks;

/// How far a kick reaches (units): the body's half width × a factor, JA's
/// staff kick range and a little.
pub const REACH: f32 =
    sim_world::motion::HALF_WIDTH * kicks::REACH_TIMES + kicks::STAFF_RANGE + kicks::REACH_PAD;
/// The kick's knockdown (ms).
pub const DOWN_MS: u64 = kicks::DOWN_MS;
/// The toss's lift (units/s).
pub const LIFT: f32 = kicks::LIFT;

/// [`REACH`] reading a live [`rules::RuleBook`].
pub fn reach(book: &rules::RuleBook) -> f32 {
    let kicks = &book.saber_moves.kicks;
    sim_world::motion::HALF_WIDTH * kicks.reach_times + kicks.staff_range + kicks.reach_pad
}

/// A kick under way this tick.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Kick {
    /// Flat unit direction.
    pub direction: Vec3,
    pub reach: f32,
    /// The toss's roll range (units/s).
    pub push: (f32, f32),
}

/// A kick's direction, reach and push.
fn strike(direction: Vec3, reach: f32, push: (f32, f32)) -> Kick {
    Kick {
        direction,
        reach,
        push,
    }
}

/// How long `anim`, at `timer` ms left, has played and has left (ms).
fn played(anims: &AnimTable, anim: Anim, timer: i32) -> (i32, i32) {
    (anims.get(anim).length_ms() - timer, timer)
}

/// A window `[from, left]`: at least `from` ms played and `left` to go.
fn open([from, left]: [i32; 2], (elapsed, remaining): (i32, i32)) -> bool {
    elapsed >= from && remaining >= left
}

/// The kick that strikes this tick, if any: the torso's hilt bash, or
/// what the legs play.
pub fn kick(ps: &MotionState, anims: &AnimTable, now: u64) -> Option<Kick> {
    kick_with_rules(ps, anims, now, false, &rules::DEFAULTS)
}

/// How far (percent) the split kick has played at `timer` ms left, at its
/// slowed speed (`motion::clip_speed`).
pub fn split_pct(anims: &AnimTable, timer: i32, book: &rules::RuleBook) -> i32 {
    let speed = sim_world::motion::clip_speed_with_rules(BOTH_A7_KICK_RL, book).fmax(f32::EPSILON);
    let total = (anims.get(BOTH_A7_KICK_RL).length_ms() as f32 / speed).round() as i32;
    if total > 0 {
        (total - timer) * 100 / total
    } else {
        0
    }
}

/// [`kick`] reading a live [`rules::RuleBook`]. A kicker with `bare` hands
/// splits only while both legs are stretched out
/// (`duel::kicks::SPLIT_WINDOW_PCT`), with its own push
/// (`duel::kicks::SPLIT_PUSH`). Any other split kick strikes through its
/// clip with the heavy push, as Jedi Academy's does.
pub fn kick_with_rules(
    ps: &MotionState,
    anims: &AnimTable,
    now: u64,
    bare: bool,
    book: &rules::RuleBook,
) -> Option<Kick> {
    let kicks = &book.saber_moves.kicks;
    let reach = reach(book);
    let yaw = ps.view[1];
    let turned = |turn: f32| math::angle_vectors([0.0, yaw + turn, 0.0]);
    let (ahead, right, _) = turned(0.0);
    let behind = math::scale(ahead, -1.0);
    let left = math::scale(right, -1.0);
    let plain = (kicks.push[0], kicks.push[1]);
    let hard = (kicks.hard_push[0], kicks.hard_push[1]);

    if ps.torso.anim == BOTH_A7_HILT {
        let timing = played(anims, ps.torso.anim, ps.torso.timer);
        return open(kicks.window_ms, timing).then(|| strike(ahead, reach, plain));
    }

    let timing = played(anims, ps.legs.anim, ps.legs.timer);
    let elapsed = timing.0;
    let within = |window: [i32; 2], direction: Vec3| {
        open(window, timing).then(|| strike(direction, reach, plain))
    };
    match ps.legs.anim {
        BOTH_GETUP_BROLL_B | BOTH_GETUP_BROLL_F | BOTH_A7_KICK_F => within(kicks.window_ms, ahead),
        BOTH_A7_KICK_B => within(kicks.window_ms, behind),
        BOTH_A7_KICK_R => within(kicks.window_ms, right),
        BOTH_A7_KICK_L => within(kicks.window_ms, left),
        BOTH_A7_KICK_F_AIR => within(kicks.air_window_ms, ahead),
        BOTH_A7_KICK_B_AIR => within(kicks.air_window_ms, behind),
        BOTH_A7_KICK_R_AIR => within(kicks.air_window_ms, right),
        BOTH_A7_KICK_L_AIR => within(kicks.air_window_ms, left),
        BOTH_A7_KICK_S => {
            let [from, until] = kicks.spin_ms;
            (from <= elapsed && elapsed < until).then(|| {
                // The spin turns a step clockwise with every slice played.
                let slice = (elapsed - from) / kicks.spin_slice_ms;
                let (spun, _, _) = turned((-kicks.spin_turn) * slice as f32);
                strike(spun, reach, hard)
            })
        }
        BOTH_A7_KICK_BF => {
            let [front, back, done] = kicks.back_front_ms;
            let direction = if front <= elapsed && elapsed < back {
                ahead
            } else if back <= elapsed && elapsed < done {
                behind
            } else {
                return None;
            };
            Some(strike(direction, reach + kicks.back_front_reach, hard))
        }
        BOTH_A7_KICK_RL => {
            let [from, until] = book.duel.kicks.split_window_pct;
            let pct = split_pct(anims, ps.legs.timer, book);
            if bare && !(from..=until).contains(&pct) {
                return None;
            }
            let frame = now / u64::from(power::ja_frame_ms(book));
            let direction = if frame % 2 == 1 { right } else { left };
            let [least, most] = book.duel.kicks.split_push;
            let push = if bare { (least, most) } else { hard };
            Some(strike(direction, reach + kicks.split_reach, push))
        }
        _ => None,
    }
}

/// Whether a kick floors the one it hits: not one already down or
/// falling, nor one standing idle with a saber in hand.
pub fn floors(ps: &MotionState, weapon_wait_ms: i32, saber_in_hand: bool, floored: bool) -> bool {
    let idle_with_saber = weapon_wait_ms <= 0 && saber_in_hand && ps.ground.is_some();
    !(floored || is_knockdown(ps.legs.anim) || is_knockdown(ps.torso.anim) || idle_with_saber)
}
