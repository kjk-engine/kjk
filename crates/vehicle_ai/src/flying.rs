//! What every pilot of a ship can do: turn to a direction, get past other ships, keep
//! a place in a formation and find an enemy.

use collision::trig::atan2_deg;
use sim_core::math::{Vec3, add, dot, fclamp, fmax, mad, scale, sub};
use sim_core::{SimId, SimRng};
use sim_world::craft::{ControlFrame, vehicle_buttons};
use vehicle_api::{PilotView, Place, SeenCraft, Targets, apart};

/// How a pilot has the ship in the hand.
pub(crate) struct Hand {
    /// How much of the ship's turn rate the pilot uses.
    pub turn_share: f32,
    /// How many seconds ahead the pilot looks for other ships in the way.
    pub avoid_s: f32,
    /// The craft that the pilot has in mind.
    pub target: Option<SimId>,
}

/// The largest values of the axes of a [`ControlFrame`].
pub(crate) const FULL_ROTATE: f32 = 32_767.0;
pub(crate) const FULL_TRANSLATE: f32 = 127.0;
pub(crate) const FULL_THROTTLE: f32 = 255.0;

/// How hard the pilot turns towards a direction: with full deflection from this
/// many radians on.
const FULL_TURN_RAD: f32 = 0.35;

/// A target that is lost only when it is this many times as far away as the pilot
/// can see. The pilot thus does not change its mind at the edge.
const LET_GO: f32 = 1.2;

/// A ship out of its place comes back by this share of the distance in a second.
const CLOSING_HZ: f32 = 0.5;

/// A ship in a formation flies at a point this many seconds ahead of its place, or
/// this many metres when the squad is slow. A shorter way would make it swing from one
/// side to the other.
const AHEAD_S: f32 = 1.5;
const AHEAD_M: f32 = 60.0;

/// A ship that is this far from its place and looks at it uses its boost.
const CATCH_UP_M: f32 = 600.0;
const CATCH_UP_DEG: f32 = 15.0;

/// The thrusters to the sides push with full strength when the place is this far to
/// one side.
const FULL_STRAFE_M: f32 = 25.0;

/// A ship in a formation rolls with full deflection from this many degrees on.
const FULL_ROLL_DEG: f32 = 60.0;

pub(crate) const RADIANS: f32 = std::f32::consts::PI / 180.0;

/// Whom a pilot attacks who sees `sight_m` far: whom the squad picked, or `kept` as long
/// as it is there, or else the nearest enemy.
pub(crate) fn prey<'a>(
    view: &'a PilotView<'_>,
    kept: Option<SimId>,
    sight_m: f32,
) -> Option<&'a SeenCraft<'a>> {
    let far = |craft: &SeenCraft<'_>| length(craft.body.pos.minus(view.own.body.pos));
    let is_target = |craft: &&SeenCraft<'_>| craft.is_foe && !craft.is_disabled;
    let nearest = || {
        let kept = kept
            .and_then(|id| view.craft(id))
            .filter(|craft| is_target(craft) && far(craft) <= sight_m * LET_GO);
        kept.or_else(|| {
            (view.others.iter())
                .filter(is_target)
                .map(|craft| (far(craft), craft))
                .filter(|(far, _)| *far <= sight_m)
                .reduce(|a, b| if b.0 < a.0 { b } else { a })
                .map(|(_, craft)| craft)
        })
    };
    match view.orders.targets {
        Targets::Own => nearest(),
        // Who has the order to attack a craft does so, also when its side is not an
        // enemy.
        Targets::Only(id) => view.craft(id).filter(|craft| !craft.is_disabled),
        Targets::Nobody => None,
    }
}

/// The controls that bring the craft to `place` and keep it there.
pub(crate) fn in_formation(view: &PilotView<'_>, place: &Place, hand: &Hand) -> ControlFrame {
    let own = &view.own;
    let way = place.at.minus(own.body.pos);
    let front = place.rot.turn_f32([1.0, 0.0, 0.0]);
    let ahead = fmax(AHEAD_M, length(place.vel) * AHEAD_S);
    let aim = mad(way, ahead, front);
    let nose = own.body.rot.turn_f32([1.0, 0.0, 0.0]);
    // The speed of the place, and more or less of it to get there.
    let speed = dot(place.vel, nose) + CLOSING_HZ * dot(way, nose);
    let share = speed / fmax(view.stats.top_speed, 1.0);
    let mut control = towards(past(view, hand, aim), [0.0; 3], 1.0, (view, hand));
    let share = fclamp(share, -0.5, 1.0);
    control.translate[0] = (share * FULL_TRANSLATE) as i8;
    control.throttle = (fmax(share, 0.0) * FULL_THROTTLE) as u8;
    let own_way = own.body.rot.inverse().turn_f32(way);
    let push = |metres: f32| (fclamp(metres / FULL_STRAFE_M, -1.0, 1.0) * FULL_TRANSLATE) as i8;
    // The second axis of the controls points to the right.
    control.translate[1] = push(-own_way[1]);
    control.translate[2] = push(own_way[2]);
    if length(way) > CATCH_UP_M && apart(nose, way) < CATCH_UP_DEG {
        control.buttons |= vehicle_buttons::BOOST;
    }
    // The top of the craft turns to where the top of the leader is. A positive roll
    // lowers the right side.
    let above = place.rot.turn_f32([0.0, 0.0, 1.0]);
    let above = own.body.rot.inverse().turn_f32(above);
    let lean = atan2_deg(-above[1], above[2]);
    control.rotate[2] = (fclamp(lean / FULL_ROLL_DEG, -1.0, 1.0) * FULL_ROTATE) as i16;
    control
}

/// The direction `way`, but past every other craft that would be hit.
pub(crate) fn past(view: &PilotView<'_>, hand: &Hand, way: Vec3) -> Vec3 {
    let own = &view.own;
    let mut way = scale(way, 1.0 / fmax(length(way), f32::MIN_POSITIVE));
    for other in view.others {
        let from_other = own.body.pos.minus(other.body.pos);
        let closing = sub(own.body.vel, other.body.vel);
        let wide = dot(closing, closing);
        if wide <= 1.0 {
            continue;
        }
        let when = fclamp(-dot(from_other, closing) / wide, 0.0, hand.avoid_s);
        let miss = mad(from_other, when, closing);
        let both = own.vehicle.reach + other.vehicle.reach;
        // The pilot comes closer to its target than to anybody else.
        let room = if hand.target == Some(other.id) {
            both
        } else {
            both * view.rules.room
        };
        let by = length(miss);
        if when <= 0.0 || by >= room {
            continue;
        }
        // Who flies exactly at the middle of the other craft goes over it.
        let out = if by > 1.0 {
            scale(miss, 1.0 / by)
        } else {
            own.body.rot.turn_f32([0.0, 0.0, 1.0])
        };
        way = add(way, scale(out, 2.0 * (1.0 - by / room) + 0.5));
    }
    way
}

/// The controls that turn the craft towards `way` and fly on with `share` of its
/// top speed. `swing` is how fast this direction turns itself, in radians per
/// second about the axes of the frame.
pub(crate) fn towards(
    way: Vec3,
    swing: Vec3,
    share: f32,
    (view, hand): (&PilotView<'_>, &Hand),
) -> ControlFrame {
    let into = view.own.body.rot.inverse();
    let (own, swing) = (into.turn_f32(way), into.turn_f32(swing));
    let flat = (own[0] * own[0] + own[1] * own[1]).sqrt();
    let most = hand.turn_share;
    // `able` is the turn rate of the craft about this axis.
    let rate = |degrees: f32, swing: f32, able: f32| {
        let share = degrees * RADIANS / FULL_TURN_RAD + swing / fmax(able, 0.01);
        (fclamp(share, -most, most) * FULL_ROTATE) as i16
    };
    let [pitch, yaw, _] = view.stats.turn;
    // A craft whose target is behind it turns first and pitches later.
    let left = atan2_deg(own[1], own[0]);
    let up = atan2_deg(own[2], flat);
    let ahead = if own[0] > 0.0 {
        share
    } else {
        share * view.rules.turns_at
    };
    // The pilot steers against engines that push on one side.
    let [pulls_up, pulls_left] = view.stats.pull.map(|pull| pull * fmax(ahead, 0.0));
    ControlFrame {
        translate: [(ahead * FULL_TRANSLATE) as i8, 0, 0],
        throttle: (ahead * FULL_THROTTLE) as u8,
        // The nose goes up when the turn about the axis to the left is negative.
        rotate: [
            rate(up, -swing[1] - pulls_up, pitch),
            rate(left, swing[2] - pulls_left, yaw),
            0,
        ],
        ..ControlFrame::default()
    }
}

/// A number from -1 to 1.
pub(crate) fn signed(dice: &mut SimRng) -> f32 {
    const STEPS: u32 = 2_001;
    dice.below(STEPS) as f32 / 1_000.0 - 1.0
}

pub(crate) fn length(way: Vec3) -> f32 {
    dot(way, way).sqrt()
}

/// `way` with the length 1.
pub(crate) fn unit(way: Vec3) -> Vec3 {
    scale(way, 1.0 / fmax(length(way), f32::MIN_POSITIVE))
}
