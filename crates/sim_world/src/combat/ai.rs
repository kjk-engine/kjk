//! Creature AI mind state carried on `Fighter`.

use sim_core::SimId;

use super::pace::Pace;
use super::troop::Troop;
use crate::input::{Command, Seat};
use crate::math::{self, Vec3};
use crate::motion::MotionState;
use crate::walk::Walker;

/// What a mind is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Task {
    #[default]
    Idle,
    Engage,
    Chase,
    Follow,
}

pub const TASKS: [Task; 4] = [Task::Idle, Task::Engage, Task::Chase, Task::Follow];

/// Smooth step-aside target for an idle bystander nudged out of a walker's way.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct YieldStep {
    pub to: Vec3,
    pub by: SimId,
    pub until_ms: u64,
}

impl YieldStep {
    pub const BLANK: YieldStep = YieldStep {
        to: [0.0; 3],
        by: SimId(0),
        until_ms: 0,
    };
}

/// A mind's fixed-size state carried in snapshots.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Mind {
    pub task: Task,
    pub leader: Option<Seat>,
    pub driver: Option<Seat>,
    pub steered: bool,
    pub queued: bool,
    pub moving: bool,
    pub wandering: bool,
    pub waits_at_shut: bool,
    pub walker: Option<Walker>,
    pub yield_step: Option<YieldStep>,
    pub last_seen: Option<(Vec3, u64)>,
    pub cast_after: u64,
    pub hold: u16,
    pub hold_until: u64,
    pub selected: u8,
    pub aware_at: u64,
    pub pace: Pace,
    pub troop: Troop,
    pub intense_until: u64,
    pub used_at: [u64; 5],
    pub feat_at: u64,
}

impl Mind {
    /// A companion of `seat`.
    pub fn companion(seat: Seat) -> Mind {
        Mind {
            leader: Some(seat),
            ..Mind::default()
        }
    }

    /// Walks to `goal`: a new walk if it had none or the goal moved more than
    /// `moved` units (seen from above) from the one it had.
    pub fn walk_to(&mut self, goal: Vec3, moved: f32) -> &mut Walker {
        self.walk_to_with_links(goal, moved, false)
    }

    /// Like [`Self::walk_to`], additionally replanning on vertical storey
    /// shifts when `has_links` is true.
    pub fn walk_to_with_links(&mut self, goal: Vec3, moved: f32, has_links: bool) -> &mut Walker {
        self.yield_step = None;
        if self.walker.is_some_and(|walker| walker.is_crossing_link()) {
            let walker = self.walker.as_mut().expect("checked above");
            walker.goal = goal;
            return walker;
        }
        let carry = self.walker.filter(|walker| {
            let d = [walker.goal[0] - goal[0], walker.goal[1] - goal[1]];
            let dz = (walker.goal[2] - goal[2]).abs();
            d[0] * d[0] + d[1] * d[1] > moved * moved || (has_links && dz > 2.0 / collision::UNIT)
        });
        if self.walker.is_none() || carry.is_some() {
            let mut next = Walker::new(goal);
            if let Some(prev) = carry.filter(|prev| !prev.stuck()) {
                next.bumps = prev.bumps;
                next.bumped = prev.bumped;
                next.avoid = prev.avoid;
                next.progress_ms = prev.progress_ms;
                next.stage2_start_mm = if prev.stage == 2 { u32::MAX } else { 0 };
                next.reroutes = prev.reroutes;
                next.stage = prev.stage;
                next.replanned_ms = prev.replanned_ms;
                next.stage2_left_ms = prev.stage2_left_ms;
            }
            self.walker = Some(next);
        }
        self.walker.as_mut().expect("set above")
    }
}

/// The pitch and yaw (degrees; pitch positive looking down) that look from
/// `from` at `to`.
#[inline]
pub fn aim(from: Vec3, to: Vec3) -> (f32, f32) {
    let d = crate::math::sub(to, from);
    let flat = crate::math::flat_length(d);
    (
        crate::math::atan2_deg(-d[2], flat),
        crate::math::atan2_deg(d[1], d[0]),
    )
}

/// `a` − `b` in degrees, in (−180, 180].
#[inline]
pub fn turn(a: f32, b: f32) -> f32 {
    let mut d = a - b;
    while d > 180.0 {
        d -= 360.0;
    }
    while d <= -180.0 {
        d += 360.0;
    }
    d
}

/// A creature fires while its view is within this many degrees of its aim.
pub const FIRE_CONE: f32 = ::rules::ai::hands::FIRE_CONE;

/// A number in [−1, 1] from a window's number, `id` and `salt`.
#[inline]
fn hash(window: u64, id: SimId, salt: u64) -> f32 {
    sim_core::rng::hashed(window, id.0, salt) * 2.0 - 1.0
}

/// A number in [0, 1) from a window's number, `id` and `salt`: a mind's dice.
#[inline]
pub fn dice(window: u64, id: SimId, salt: u64) -> f32 {
    ((hash(window, id, salt) + 1.0) * 0.5).min(0.999_999)
}

/// The pitch and yaw (degrees) a view at `player`'s turns to in `msec` on
/// its way to `pitch`, `yaw`, at `rate` degrees a second.
#[inline]
pub fn turned(player: &MotionState, (pitch, yaw): (f32, f32), rate: f32, msec: u32) -> (f32, f32) {
    let most = rate * msec as f32 / 1000.0;
    let toward = |from: f32, to: f32| from + turn(to, from).clamp(-most, most);
    (toward(player.view[0], pitch), toward(player.view[1], yaw))
}

/// The command that turns `player`'s view to `pitch`, `yaw`.
#[inline]
pub fn looking(player: &MotionState, pitch: f32, yaw: f32) -> Command {
    let short = |degrees: f32, axis: usize| {
        math::degrees_to_short(degrees).wrapping_sub(player.view_offset[axis])
    };
    Command {
        angles: [short(pitch, 0), short(yaw, 1), player.command_angles[2]],
        ..Command::default()
    }
}

/// How near (units, centre to centre) a creature whose blows reach `reach`
/// comes before it attacks (`ai.hands.blow_share` of it).
#[inline]
pub fn blow_from_with_rules(reach: f32, book: &::rules::RuleBook) -> f32 {
    reach * book.ai.hands.blow_share
}
