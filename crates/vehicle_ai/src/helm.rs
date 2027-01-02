//! The helm of a ship that flies by order and not by stick.
//!
//! An order is a direction, or a distance to another craft and the side that points
//! there. The players on a bridge give it (`sim::action::HelmOrder`), and the captain of
//! an AI ship gives one too (`crate::Captain`). Both ships then fly in the same way.
//!
//! To keep a side to a craft the ship flies around it. When it is too far away or too
//! close, it turns its nose a little towards the craft or away from it. The further it is
//! from the right distance, the more it turns, and far away it flies straight there.

use collision::trig::{atan2_deg, sin_cos_deg};
use sim_core::SimRng;
use sim_core::math::{Vec3, add, dot, fclamp, fmax, mad, scale, sub};
use sim_core::quat::cross;
use sim_world::craft::{ControlFrame, Course, CraftPilot, Helm, HelmSide};
use vehicle_api::{ModelKey, PilotModel, PilotView, SeenCraft, Steering};

use crate::flying::{
    FULL_ROTATE, FULL_THROTTLE, FULL_TRANSLATE, Hand, RADIANS, length, past, unit,
};

/// Carries out the orders for a helm: `model = "helm"`. It has no plans of its own.
#[derive(Debug, Clone, Copy, Default)]
pub struct Helmsman;

/// The places of the numbers in [`Helmsman::KEYS`].
mod key {
    pub const TURN_SHARE: usize = 0;
    pub const SETTLE: usize = 1;
    pub const AVOID: usize = 2;
    pub const COUNT: usize = 3;
}

/// The numbers that every model needs that flies a ship by order.
pub(crate) const TURN_SHARE: ModelKey = ModelKey::with(
    "turn_share",
    1.0,
    [0.1, 1.0],
    "How much of the ship's turn rate the helm uses.",
);
pub(crate) const SETTLE: ModelKey = ModelKey::with(
    "settle_s",
    3.0,
    [0.1, 60.0],
    "How soon the helm wants to be at the end of a turn. A heavy ship that swings past the right direction needs a larger number.",
);
pub(crate) const AVOID: ModelKey = ModelKey::with(
    "avoid_s",
    8.0,
    [0.0, 60.0],
    "How many seconds ahead the helm looks for other ships in the way.",
);

/// From this share of the wanted distance on, a ship that is out of place flies straight
/// towards the other craft or away from it.
const BAND: f32 = 0.5;

/// A ship that only turns its front or its rear to the other craft makes up for this share
/// of the distance in a second.
const CLOSING_HZ: f32 = 0.2;

/// The thrusters to the sides push with full strength when the ship is this far out of
/// place, in metres.
const FULL_SIDE_M: f32 = 60.0;

/// A ship that hardly moves keeps its nose along its side to the other craft. This is the
/// share of its top speed from which on the nose follows the way that it flies.
const STEADY: f32 = 0.1;

/// Most ships fly backwards at about this share of their top speed.
const REVERSE: f32 = 0.2;

/// The top of a ship points up in its cell unless its course goes up or down by more than
/// about 70 degrees. The number is the cosine of that.
const LEVEL: f32 = 0.35;

/// How a ship should fly now.
struct Goal {
    /// Where the nose and the top point. The top does not have to be at a right angle.
    nose: Vec3,
    top: Vec3,
    /// How fast it flies, in metres per second along the axes of the frame.
    vel: Vec3,
    /// How far it is out of place, in metres. The thrusters to the sides bring it there.
    push: Vec3,
    /// How fast the direction of the nose turns itself, in radians per second about the axes
    /// of the frame.
    swing: Vec3,
}

impl Helmsman {
    const KEYS: [ModelKey; key::COUNT] = [TURN_SHARE, SETTLE, AVOID];
}

impl PilotModel for Helmsman {
    fn id(&self) -> &'static str {
        "helm"
    }

    fn keys(&self) -> &'static [ModelKey] {
        &Self::KEYS
    }

    fn looks_ahead_s(&self, numbers: &[f32]) -> f32 {
        numbers[key::AVOID]
    }

    fn plan(&self, _: &mut CraftPilot, _: &PilotView<'_>, _: &mut SimRng) {}

    fn steer(&self, _: &CraftPilot, view: &PilotView<'_>) -> Steering {
        let n = view.numbers;
        let control = view.orders.helm.map(|helm| {
            let hand = Hand {
                turn_share: n[key::TURN_SHARE],
                avoid_s: n[key::AVOID],
                target: helm.target(),
            };
            by_order(&helm, view, &hand, n[key::SETTLE])
        });
        Steering {
            control: control.unwrap_or_else(ControlFrame::default),
            fires: 0,
        }
    }
}

/// The controls of a ship that carries out `helm`. A ship whose order is about a craft that
/// is gone stops.
pub(crate) fn by_order(
    helm: &Helm,
    view: &PilotView<'_>,
    hand: &Hand,
    settle_s: f32,
) -> ControlFrame {
    let cruise = f32::from(helm.speed) / 255.0 * view.stats.top_speed;
    let goal = match helm.course {
        Course::Heading(turn) => {
            let nose = turn.turn_f32([1.0, 0.0, 0.0]);
            Goal {
                nose,
                top: turn.turn_f32([0.0, 0.0, 1.0]),
                vel: scale(nose, cruise),
                push: [0.0; 3],
                swing: [0.0; 3],
            }
        }
        Course::Keep { to, side, far_m } => {
            let Some(to) = view.craft(to) else {
                return ControlFrame::default();
            };
            keep(view, to, (side, f32::from(far_m)), cruise)
        }
    };
    fly(&goal, view, hand, settle_s)
}

/// How a ship flies that stays `far_m` metres away from `to` and points `side` there.
fn keep(
    view: &PilotView<'_>,
    to: &SeenCraft<'_>,
    (side, far_m): (HelmSide, f32),
    cruise: f32,
) -> Goal {
    let own = &view.own.body;
    let way = to.body.pos.minus(own.pos);
    let far = fmax(length(way), 1.0);
    let there = scale(way, 1.0 / far);
    let top_speed = view.stats.top_speed;
    let off = far - far_m;
    let top = above(view, there);
    let around = cross(there.map(f64::from), top.map(f64::from)).map(|part| part as f32);
    let (nose, vel) = match side {
        HelmSide::Front | HelmSide::Rear => {
            let closing = fclamp(off * CLOSING_HZ, -top_speed, top_speed);
            let nose = match side {
                HelmSide::Rear => scale(there, -1.0),
                _ => there,
            };
            (nose, mad(to.body.vel, closing, there))
        }
        HelmSide::Left | HelmSide::Right => {
            // Ahead along the circle around the other craft.
            let along = match side {
                HelmSide::Right => scale(around, -1.0),
                _ => around,
            };
            let band = fmax(far_m * BAND, view.own.vehicle.reach + to.vehicle.reach);
            let slack = fclamp(off / band, -1.0, 1.0);
            let (sin, cos) = sin_cos_deg(90.0 * slack);
            let by = mad(scale(along, cos), sin, there);
            // Whoever is out of place hurries.
            let hurry = if slack < 0.0 { -slack } else { slack };
            let speed = cruise + (top_speed - cruise) * hurry;
            let vel = mad(to.body.vel, speed, by);
            let fast = length(vel);
            let vel = if fast > top_speed {
                scale(vel, top_speed / fast)
            } else {
                vel
            };
            (mad(vel, STEADY * top_speed, along), vel)
        }
    };
    let away = sub(to.body.vel, own.vel);
    let swing = cross(there.map(f64::from), away.map(f64::from));
    Goal {
        nose,
        top,
        vel,
        push: scale(there, off),
        swing: scale(swing.map(|part| part as f32), 1.0 / far),
    }
}

/// Where the top of a ship points that has something in the direction `there`: up in the
/// cell, or as it points now when `there` goes up or down. It is at a right angle to
/// `there` and has the length 1.
fn above(view: &PilotView<'_>, there: Vec3) -> Vec3 {
    let own = |axis: Vec3| view.own.body.rot.turn_f32(axis);
    let beside = |up: Vec3| mad(up, -dot(up, there), there);
    [[0.0, 0.0, 1.0], own([0.0, 0.0, 1.0])]
        .map(beside)
        .into_iter()
        .find(|up| length(*up) > LEVEL)
        .map_or_else(|| unit(beside(own([1.0, 0.0, 0.0]))), unit)
}

/// The controls that bring the ship to `goal`.
fn fly(goal: &Goal, view: &PilotView<'_>, hand: &Hand, settle_s: f32) -> ControlFrame {
    let own = &view.own.body;
    let into = own.rot.inverse();
    let ahead = unit(into.turn_f32(past(view, hand, goal.nose)));
    let up = into.turn_f32(goal.top);
    let up = mad(up, -dot(up, ahead), ahead);
    let up = if length(up) > 0.01 {
        unit(up)
    } else {
        // The way past another ship goes straight up. The ship does not roll meanwhile.
        unit([-ahead[2], 0.0, ahead[0]])
    };
    let left = cross(up.map(f64::from), ahead.map(f64::from)).map(|part| part as f32);
    // The three directions are the turn that is still missing. It goes around one axis.
    let axis = [left[2] - up[1], up[0] - ahead[2], ahead[1] - left[0]];
    let twice = length(axis);
    let cosine = ahead[0] + left[1] + up[2] - 1.0;
    let missing = atan2_deg(twice, cosine) * RADIANS;
    let axis = if twice > 1.0e-4 {
        scale(axis, 1.0 / twice)
    } else {
        // Nothing is missing, or half a turn. That goes around to the left.
        [0.0, 0.0, 1.0]
    };
    let turn = add(
        scale(axis, missing / fmax(settle_s, 0.1)),
        into.turn_f32(goal.swing),
    );
    let nose = own.rot.turn_f32([1.0, 0.0, 0.0]);
    let share = dot(goal.vel, nose) / fmax(view.stats.top_speed, 1.0);
    let share = fclamp(share, -REVERSE, 1.0);
    // The helm steers against engines that push on one side.
    let [pulls_up, pulls_left] = view.stats.pull.map(|pull| pull * fmax(share, 0.0));
    let [pitch, yaw, roll] = view.stats.turn;
    let shares = [
        (-turn[1] - pulls_up) / fmax(pitch, 0.001),
        (turn[2] - pulls_left) / fmax(yaw, 0.001),
        turn[0] / fmax(roll, 0.001),
    ];
    // When one axis is at its limit the others wait for it. The nose then goes the shortest
    // way.
    let most = (shares.iter()).fold(hand.turn_share, |most, share| {
        fmax(most, if *share < 0.0 { -share } else { *share })
    });
    let rotate = shares.map(|share| (share * hand.turn_share / most * FULL_ROTATE) as i16);
    let lever = if share < 0.0 { share / REVERSE } else { share };
    let [_, port, rise] = into.turn_f32(goal.push);
    let push = |metres: f32| (fclamp(metres / FULL_SIDE_M, -1.0, 1.0) * FULL_TRANSLATE) as i8;
    ControlFrame {
        // The second axis of the controls points to the right.
        translate: [(lever * FULL_TRANSLATE) as i8, push(-port), push(rise)],
        throttle: (fmax(lever, 0.0) * FULL_THROTTLE) as u8,
        rotate,
        ..ControlFrame::default()
    }
}
