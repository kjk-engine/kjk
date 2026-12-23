//! A pilot who fights in open space.
//!
//! The pilot looks for the nearest enemy, flies at it, and fires when the nose
//! points at the place where the shots will meet it. Close to the enemy the pilot
//! breaks away, gets some distance and comes back. The pilot sees where the enemy
//! is only now and then, so an enemy that turns quickly is harder to hit.

use collision::trig::{atan2_deg, sin_cos_deg};
use sim_core::SimRng;
use sim_core::math::{Vec3, add, dot, fclamp, fmax, mad, scale, sub};
use sim_core::quat::cross;
use sim_world::craft::{ControlFrame, CraftPilot, triggers, vehicle_buttons};
use vehicle_api::{GunReach, ModelKey, PilotModel, PilotView, SeenCraft, Steering};

/// Fights in open space: `model = "fighter"`.
#[derive(Debug, Clone, Copy, Default)]
pub struct Fighter;

/// The places of the numbers in [`Fighter::KEYS`].
mod key {
    pub const SIGHT: usize = 0;
    pub const REACTION: usize = 1;
    pub const AIM_ERROR: usize = 2;
    pub const TURN_SHARE: usize = 3;
    pub const FIRE_ANGLE: usize = 4;
    pub const FIRE_RANGE: usize = 5;
    pub const BREAK: usize = 6;
    pub const BREAK_TIME: usize = 7;
    pub const CHASE: usize = 8;
    pub const AVOID: usize = 9;
    pub const COUNT: usize = 10;
}

/// What the pilot does now ([`CraftPilot::mode`]).
mod mode {
    /// There is no enemy. The craft stops.
    pub const WAIT: u8 = 0;
    /// The craft flies at its target and fires.
    pub const ATTACK: u8 = 1;
    /// The craft gets away from its target, to come back later.
    pub const BREAK: u8 = 2;
}

/// The largest values of the axes of a [`ControlFrame`].
const FULL_ROTATE: f32 = 32_767.0;
const FULL_TRANSLATE: f32 = 127.0;
const FULL_THROTTLE: f32 = 255.0;

/// How hard the pilot turns towards a direction: with full deflection from this
/// many radians on.
const FULL_TURN_RAD: f32 = 0.35;

/// How far away the place is that the craft flies to when it breaks away, in
/// lengths of the distance at which it does so.
const AWAY: f32 = 6.0;

/// A target that is lost only when it is this many times as far away as the pilot
/// can see. The pilot thus does not change its mind at the edge.
const LET_GO: f32 = 1.2;

const RADIANS: f32 = std::f32::consts::PI / 180.0;

/// The steps of a full turn in [`CraftPilot::error`].
const STEPS_PER_DEG: f32 = 65_536.0 / 360.0;

impl Fighter {
    const KEYS: [ModelKey; key::COUNT] = [
        ModelKey::with(
            "sight_m",
            8_000.0,
            [100.0, 100_000.0],
            "How far away the pilot sees an enemy.",
        ),
        ModelKey::with(
            "reaction_ms",
            400.0,
            [0.0, 5_000.0],
            "How long it takes until the pilot notices that the enemy turned.",
        ),
        ModelKey::with(
            "aim_error_deg",
            1.0,
            [0.0, 20.0],
            "How far the pilot aims past the enemy at most.",
        ),
        ModelKey::with(
            "turn_share",
            0.8,
            [0.1, 1.0],
            "How much of the ship's turn rate the pilot uses.",
        ),
        ModelKey::with(
            "fire_angle_deg",
            3.0,
            [0.1, 45.0],
            "The pilot fires when the nose is closer to the right direction than this.",
        ),
        ModelKey::with(
            "fire_range_share",
            0.7,
            [0.05, 1.0],
            "The pilot fires from this share of the reach of the guns on.",
        ),
        ModelKey::with(
            "break_m",
            150.0,
            [10.0, 10_000.0],
            "The pilot breaks away when the enemy is closer than this. The sizes of both ships come on top.",
        ),
        ModelKey::with(
            "break_ms",
            3_500.0,
            [100.0, 60_000.0],
            "How long the pilot flies away before the next attack.",
        ),
        ModelKey::with(
            "chase_m",
            500.0,
            [10.0, 50_000.0],
            "From this distance on the pilot slows down to the speed of the enemy.",
        ),
        ModelKey::with(
            "avoid_s",
            3.0,
            [0.0, 30.0],
            "How many seconds ahead the pilot looks for other ships in the way.",
        ),
    ];
}

impl PilotModel for Fighter {
    fn id(&self) -> &'static str {
        "fighter"
    }

    fn keys(&self) -> &'static [ModelKey] {
        &Self::KEYS
    }

    fn plan(&self, pilot: &mut CraftPilot, view: &PilotView<'_>, dice: &mut SimRng) {
        let (n, own) = (view.numbers, &view.own);
        let far = |craft: &SeenCraft<'_>| length(craft.body.pos.minus(own.body.pos));
        let is_target = |craft: &&SeenCraft<'_>| craft.is_foe && !craft.is_disabled;
        let kept = (pilot.target)
            .and_then(|id| view.craft(id))
            .filter(|craft| is_target(craft) && far(craft) <= n[key::SIGHT] * LET_GO);
        let target = kept.or_else(|| {
            (view.others.iter())
                .filter(is_target)
                .map(|craft| (far(craft), craft))
                .filter(|(far, _)| *far <= n[key::SIGHT])
                .reduce(|a, b| if b.0 < a.0 { b } else { a })
                .map(|(_, craft)| craft)
        });
        let Some(target) = target else {
            pilot.target = None;
            pilot.mode = mode::WAIT;
            return;
        };
        let is_new = pilot.target != Some(target.id);
        pilot.target = Some(target.id);
        if is_new || view.now_ms >= pilot.seen_ms + n[key::REACTION] as u64 {
            // The turn of the enemy shows only from the second look on.
            let since = view.now_ms.saturating_sub(pilot.seen_ms) as f32 / 1_000.0;
            pilot.accel = if is_new || since <= 0.0 {
                [0.0; 3]
            } else {
                scale(sub(target.body.vel, pilot.vel), 1.0 / since)
            };
            pilot.seen_ms = view.now_ms;
            pilot.place = target.body.pos;
            pilot.vel = target.body.vel;
            pilot.error = [0; 2].map(|_: i16| {
                let most = n[key::AIM_ERROR] * STEPS_PER_DEG;
                (most * signed(dice)) as i16
            });
        }
        if !is_new && pilot.mode == mode::BREAK && view.now_ms < pilot.until_ms {
            return;
        }
        let near = n[key::BREAK] + own.vehicle.reach + target.vehicle.reach;
        if far(target) > near {
            pilot.mode = mode::ATTACK;
            return;
        }
        // Past the enemy and to one side, so that the two do not collide.
        let sideways = [
            1.0,
            if signed(dice) < 0.0 { -1.0 } else { 1.0 },
            signed(dice),
        ];
        let way = own.body.rot.turn_f32(scale(sideways, near * AWAY));
        pilot.mode = mode::BREAK;
        pilot.until_ms = view.now_ms + n[key::BREAK_TIME] as u64;
        pilot.away = (own.body.pos)
            .past(way.map(f64::from))
            .unwrap_or(own.body.pos);
    }

    fn steer(&self, pilot: &CraftPilot, view: &PilotView<'_>) -> Steering {
        let (n, own) = (view.numbers, &view.own);
        if pilot.mode == mode::WAIT {
            return Steering::default();
        }
        if pilot.mode == mode::BREAK {
            let way = pilot.away.minus(own.body.pos);
            let mut control = towards(self.past(pilot, view, way), [0.0; 3], 1.0, view);
            control.buttons = vehicle_buttons::BOOST;
            return Steering { control, fires: 0 };
        }
        let since = view.now_ms.saturating_sub(pilot.seen_ms) as f32 / 1_000.0;
        let start = pilot.place.minus(own.body.pos);
        let to_target = curve(start, pilot.vel, pilot.accel, since);
        let vel = mad(pilot.vel, since, pilot.accel);
        let far = length(to_target);
        let away = sub(vel, own.body.vel);
        let aim = view.guns.map_or(to_target, |guns| {
            let flight = meeting(to_target, away, guns);
            curve(to_target, away, pilot.accel, flight)
        });
        // How fast the direction to the target turns. A pilot who only turned
        // towards the target would always be a little behind it.
        let around = cross(to_target.map(f64::from), away.map(f64::from));
        let swing = scale(
            around.map(|part| part as f32),
            1.0 / fmax(far * far, f32::MIN_POSITIVE),
        );
        let aim = off_by(aim, pilot.error, view);
        let speed = length(vel);
        let top = fmax(view.stats.top_speed, 1.0);
        let slack = (far - n[key::CHASE]) / fmax(n[key::CHASE], 1.0);
        let share = fclamp(speed / top + slack, 0.3, 1.0);
        let control = towards(self.past(pilot, view, aim), swing, share, view);
        let nose = own.body.rot.turn_f32([1.0, 0.0, 0.0]);
        let least = sin_cos_deg(n[key::FIRE_ANGLE]).1;
        let points = dot(nose, aim) >= least * length(aim);
        let reaches = (view.guns).is_some_and(|guns| far <= guns.reach_m * n[key::FIRE_RANGE]);
        Steering {
            control,
            fires: if points && reaches {
                triggers::FIRST
            } else {
                0
            },
        }
    }
}

impl Fighter {
    /// The direction `way`, but past every other craft that would be hit.
    fn past(self, pilot: &CraftPilot, view: &PilotView<'_>, way: Vec3) -> Vec3 {
        let own = &view.own;
        let ahead = view.numbers[key::AVOID];
        let mut way = scale(way, 1.0 / fmax(length(way), f32::MIN_POSITIVE));
        for other in view.others {
            let from_other = own.body.pos.minus(other.body.pos);
            let closing = sub(own.body.vel, other.body.vel);
            let wide = dot(closing, closing);
            if wide <= 1.0 {
                continue;
            }
            let when = fclamp(-dot(from_other, closing) / wide, 0.0, ahead);
            let miss = mad(from_other, when, closing);
            let both = own.vehicle.reach + other.vehicle.reach;
            // The pilot comes closer to its target than to anybody else.
            let room = if pilot.target == Some(other.id) {
                both
            } else {
                both * 1.5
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
}

/// Where something is after `seconds` that starts at `from` with the speed `vel`
/// and changes this speed by `accel` per second.
fn curve(from: Vec3, vel: Vec3, accel: Vec3, seconds: f32) -> Vec3 {
    mad(mad(from, seconds, vel), 0.5 * seconds * seconds, accel)
}

/// How long a shot flies until it meets a target that is at `to` and moves away
/// with `away`. A shot that never gets there takes as long as to a target that
/// stands still.
fn meeting(to: Vec3, away: Vec3, guns: GunReach) -> f32 {
    let speed = fmax(guns.speed_m_s, 1.0);
    let straight = length(to) / speed;
    let a = dot(away, away) - speed * speed;
    let b = dot(to, away);
    let c = dot(to, to);
    let root = b * b - a * c;
    if a >= 0.0 || root < 0.0 {
        return straight;
    }
    // The shot is faster than the target, so exactly one time is positive.
    (-b - root.sqrt()) / a
}

/// The direction `aim` turned by the pilot's mistake: to the left and up.
fn off_by(aim: Vec3, error: [i16; 2], view: &PilotView<'_>) -> Vec3 {
    let far = length(aim);
    let [left, up] = error.map(|steps| f32::from(steps) / STEPS_PER_DEG * RADIANS * far);
    add(aim, view.own.body.rot.turn_f32([0.0, left, up]))
}

/// The controls that turn the craft towards `way` and fly on with `share` of its
/// top speed. `swing` is how fast this direction turns itself, in radians per
/// second about the axes of the frame.
fn towards(way: Vec3, swing: Vec3, share: f32, view: &PilotView<'_>) -> ControlFrame {
    let into = view.own.body.rot.inverse();
    let (own, swing) = (into.turn_f32(way), into.turn_f32(swing));
    let flat = (own[0] * own[0] + own[1] * own[1]).sqrt();
    let most = view.numbers[key::TURN_SHARE];
    // `able` is the turn rate of the craft about this axis.
    let rate = |degrees: f32, swing: f32, able: f32| {
        let share = degrees * RADIANS / FULL_TURN_RAD + swing / fmax(able, 0.01);
        (fclamp(share, -most, most) * FULL_ROTATE) as i16
    };
    let [pitch, yaw, _] = view.stats.turn;
    // A craft whose target is behind it turns first and pitches later.
    let left = atan2_deg(own[1], own[0]);
    let up = atan2_deg(own[2], flat);
    let ahead = if own[0] > 0.0 { share } else { share * 0.5 };
    ControlFrame {
        translate: [(ahead * FULL_TRANSLATE) as i8, 0, 0],
        throttle: (ahead * FULL_THROTTLE) as u8,
        // The nose goes up when the turn about the axis to the left is negative.
        rotate: [rate(up, -swing[1], pitch), rate(left, swing[2], yaw), 0],
        ..ControlFrame::default()
    }
}

/// A number from -1 to 1.
fn signed(dice: &mut SimRng) -> f32 {
    const STEPS: u32 = 2_001;
    dice.below(STEPS) as f32 / 1_000.0 - 1.0
}

fn length(way: Vec3) -> f32 {
    dot(way, way).sqrt()
}
