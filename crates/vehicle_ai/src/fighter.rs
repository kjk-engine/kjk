//! A pilot who fights in open space.
//!
//! The pilot looks for the nearest enemy, flies at it, and fires when the nose
//! points at the place where the shots will meet it. Close to the enemy the pilot
//! breaks away, gets some distance and comes back. The pilot sees where the enemy
//! is only now and then, so an enemy that turns quickly is harder to hit.
//!
//! A pilot in a squad attacks whom the squad picks for it (`PilotView::orders`).
//! While there is nobody to attack it flies in its place of the formation.

use collision::trig::sin_cos_deg;
use sim_core::SimRng;
use sim_core::math::{Vec3, add, dot, fclamp, fmax, mad, scale, sub};
use sim_core::quat::cross;
use sim_world::craft::{CraftPilot, triggers, vehicle_buttons};
use vehicle_api::{ModelKey, PilotModel, PilotView, Steering, meeting};

use crate::flying::{Hand, RADIANS, in_formation, length, past, prey, signed, towards};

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
    pub const CHAFF: usize = 10;
    pub const COUNT: usize = 11;
}

/// What the pilot does now ([`CraftPilot::mode`]).
mod mode {
    /// There is no enemy. The craft stops.
    pub const WAIT: u8 = 0;
    /// The craft flies at its target and fires.
    pub const ATTACK: u8 = 1;
    /// The craft gets away from its target, to come back later.
    pub const BREAK: u8 = 2;
    /// The craft flies to its place in the formation and stays there.
    pub const FORM_UP: u8 = 3;
}

/// How far away the place is that the craft flies to when it breaks away, in
/// lengths of the distance at which it does so.
const AWAY: f32 = 6.0;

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
        ModelKey::with(
            "chaff_m",
            500.0,
            [0.0, 10_000.0],
            "The pilot drops chaff when a missile that follows the ship is closer than this.",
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

    fn looks_ahead_s(&self, numbers: &[f32]) -> f32 {
        numbers[key::AVOID]
    }

    fn plan(&self, pilot: &mut CraftPilot, view: &PilotView<'_>, dice: &mut SimRng) {
        let (n, own) = (view.numbers, &view.own);
        let Some(target) = prey(view, pilot.target, n[key::SIGHT]) else {
            pilot.target = None;
            pilot.mode = match view.orders.place {
                Some(_) => mode::FORM_UP,
                None => mode::WAIT,
            };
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
        if length(target.body.pos.minus(own.body.pos)) > near {
            pilot.mode = mode::ATTACK;
            return;
        }
        // Past the enemy and to one side, so that the two do not collide. The ships of
        // a squad take turns with the sides, so that they do not get in each other's
        // way.
        let chance = signed(dice);
        let is_left = match view.orders.slot {
            0 => chance >= 0.0,
            slot => slot % 2 == 1,
        };
        let sideways = [1.0, if is_left { 1.0 } else { -1.0 }, signed(dice)];
        let way = own.body.rot.turn_f32(scale(sideways, near * AWAY));
        pilot.mode = mode::BREAK;
        pilot.until_ms = view.now_ms + n[key::BREAK_TIME] as u64;
        pilot.away = (own.body.pos)
            .past(way.map(f64::from))
            .unwrap_or(own.body.pos);
    }

    fn steer(&self, pilot: &CraftPilot, view: &PilotView<'_>) -> Steering {
        let mut steering = self.flown(pilot, view);
        if (view.missile_m).is_some_and(|far| far < view.numbers[key::CHAFF]) {
            steering.control.buttons |= vehicle_buttons::COUNTERMEASURES;
        }
        steering
    }
}

impl Fighter {
    /// How the pilot flies and fires.
    fn flown(self, pilot: &CraftPilot, view: &PilotView<'_>) -> Steering {
        let (n, own) = (view.numbers, &view.own);
        let hand = Hand {
            turn_share: n[key::TURN_SHARE],
            avoid_s: n[key::AVOID],
            target: pilot.target,
        };
        if pilot.mode == mode::WAIT {
            return Steering::default();
        }
        if pilot.mode == mode::FORM_UP {
            let control = (view.orders.place).map(|place| in_formation(view, &place, &hand));
            return Steering {
                control: control.unwrap_or_default(),
                fires: 0,
            };
        }
        if pilot.mode == mode::BREAK {
            let way = pilot.away.minus(own.body.pos);
            let mut control = towards(past(view, &hand, way), [0.0; 3], 1.0, (view, &hand));
            control.buttons = vehicle_buttons::BOOST | vehicle_buttons::SPECIAL;
            return Steering { control, fires: 0 };
        }
        let since = view.now_ms.saturating_sub(pilot.seen_ms) as f32 / 1_000.0;
        let start = pilot.place.minus(own.body.pos);
        let to_target = curve(start, pilot.vel, pilot.accel, since);
        let vel = mad(pilot.vel, since, pilot.accel);
        let far = length(to_target);
        let away = sub(vel, own.body.vel);
        let aim = view.guns.map_or(to_target, |guns| {
            let flight = meeting(to_target, away, guns.speed_m_s);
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
        let control = towards(past(view, &hand, aim), swing, share, (view, &hand));
        let nose = own.body.rot.turn_f32([1.0, 0.0, 0.0]);
        let least = sin_cos_deg(n[key::FIRE_ANGLE]).1;
        let points = dot(nose, aim) >= least * length(aim);
        let reaches = (view.guns).is_some_and(|guns| far <= guns.reach_m * n[key::FIRE_RANGE]);
        let mut fires = if points && reaches {
            triggers::FIRST
        } else {
            0
        };
        if let Some((_, button)) = view.locked.filter(|(on, _)| pilot.target == Some(*on)) {
            fires |= button;
        }
        Steering { control, fires }
    }
}

/// Where something is after `seconds` that starts at `from` with the speed `vel`
/// and changes this speed by `accel` per second.
fn curve(from: Vec3, vel: Vec3, accel: Vec3, seconds: f32) -> Vec3 {
    mad(mad(from, seconds, vel), 0.5 * seconds * seconds, accel)
}

/// The direction `aim` turned by the pilot's mistake: to the left and up.
fn off_by(aim: Vec3, error: [i16; 2], view: &PilotView<'_>) -> Vec3 {
    let far = length(aim);
    let [left, up] = error.map(|steps| f32::from(steps) / STEPS_PER_DEG * RADIANS * far);
    add(aim, view.own.body.rot.turn_f32([0.0, left, up]))
}
