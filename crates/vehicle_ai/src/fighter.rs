//! A pilot who fights in open space.
//!
//! The pilot looks for the nearest enemy, flies at it, and fires when the nose
//! points at the place where the shots will meet it. Close to the enemy the pilot
//! breaks away, gets some distance and comes back. The pilot sees where the enemy
//! is only now and then, so an enemy that turns quickly is harder to hit.
//!
//! A pilot whose record has a pattern for it gets out of the line of fire when an enemy is behind
//! it (`crate::evasion`).
//!
//! A pilot in a squad attacks whom the squad picks for it (`PilotView::orders`).
//! While there is nobody to attack it flies in its place of the formation.
//!
//! A pilot can also give a fight up ([`Fighter::decide`]). It then flees, throws its cargo
//! away first, surrenders or calls for help. The numbers of the record say when.

use collision::trig::sin_cos_deg;
use sim_core::SimRng;
use sim_core::math::{Vec3, add, dot, fclamp, fmax, mad, scale, sub};
use sim_core::quat::cross;
use sim_world::craft::{Cargo, Choice, CraftPilot, triggers, vehicle_buttons};
use vehicle_api::{ModelKey, PilotModel, PilotRules, PilotView, Situation, Steering, meeting};

use crate::evasion::{Evasion, PATTERNS};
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
    pub const FLEE_HULL: usize = 11;
    pub const FLEE_ODDS: usize = 12;
    pub const YIELD_HULL: usize = 13;
    pub const DROPS_CARGO: usize = 14;
    pub const CALLS: usize = 15;
    pub const EVADE: usize = 16;
    pub const EVADE_REACH: usize = 17;
    pub const EVADE_ANGLE: usize = 18;
    pub const EVADE_TIME: usize = 19;
    pub const EVADE_TURN: usize = 20;
    pub const EVADE_SWING: usize = 21;
    pub const COUNT: usize = 22;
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
    /// The craft gets away from all of its enemies.
    pub const FLEE: u8 = 4;
    /// The craft gets out of the line of fire of an enemy behind it.
    pub const EVADE: u8 = 5;
}

/// The words of the keys that are a question.
const NO_YES: [&str; 2] = ["no", "yes"];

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
        ModelKey::with(
            "flee_hull_share",
            0.0,
            [0.0, 1.0],
            "The pilot gives the fight up when less than this share of the hull is left.",
        ),
        ModelKey::with(
            "flee_odds",
            0.0,
            [0.0, 1.0],
            "The pilot gives the fight up when its side has less than this share of the strength of both sides. With 0.5 it fights only as long as its side is the stronger one.",
        ),
        ModelKey::with(
            "yield_hull_share",
            0.0,
            [0.0, 1.0],
            "A pilot who gives up and cannot get away surrenders when less than this share of the hull is left.",
        ),
        ModelKey::choice(
            "drops_cargo",
            &NO_YES,
            "Whether a pilot who gives up throws the cargo away first, so that the enemies stop to take it.",
        ),
        ModelKey::choice(
            "calls_for_help",
            &NO_YES,
            "Whether a pilot who would give up calls the ships of its side that are close, and fights on until they come.",
        ),
        ModelKey::choice(
            "evade",
            &PATTERNS,
            "How the pilot flies when an enemy is behind it and points its nose at it. With `weave` the ship swings to the left and to the right, with `spiral` it flies around the straight line, and with `jink` it changes to a new direction all the time. It flies like this too when it breaks away or flees.",
        ),
        ModelKey::with(
            "evade_m",
            1_000.0,
            [10.0, 20_000.0],
            "The pilot evades when the enemy behind it is closer than this.",
        ),
        ModelKey::with(
            "evade_angle_deg",
            10.0,
            [0.5, 90.0],
            "The pilot evades when the nose of the enemy points less than this past the ship.",
        ),
        ModelKey::with(
            "evade_ms",
            4_000.0,
            [100.0, 60_000.0],
            "How long the pilot evades. Afterwards it fights for at least as long before it evades again.",
        ),
        ModelKey::with(
            "evade_turn_deg",
            30.0,
            [1.0, 80.0],
            "How far the ship turns away from the straight line while it evades.",
        ),
        ModelKey::with(
            "evade_swing_ms",
            3_000.0,
            [200.0, 60_000.0],
            "How long one swing of the pattern takes, from one side to the other and back.",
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

    fn aim_error_deg(&self, n: &[f32]) -> f32 {
        n[key::AIM_ERROR]
    }

    fn has_choice(&self, n: &[f32]) -> bool {
        n[key::FLEE_HULL..=key::CALLS]
            .iter()
            .any(|number| *number > 0.0)
    }

    fn decide(&self, n: &[f32], rules: &PilotRules, now: &Situation) -> Choice {
        if now.now == Choice::Surrender {
            return Choice::Surrender;
        }
        let gets_away = now.speed >= rules.gets_away;
        // Who has taken something wants to keep it.
        if now.cargo == Cargo::Loot && gets_away {
            return Choice::Flee;
        }
        let is_fleeing = matches!(now.now, Choice::Flee | Choice::DropCargo);
        let more = if is_fleeing { rules.flees_on } else { 1.0 };
        let gives_up = now.hull < n[key::FLEE_HULL] * more || now.odds < n[key::FLEE_ODDS] * more;
        if !gives_up {
            return Choice::Fight;
        }
        if n[key::CALLS] > 0.0 && now.has_friends && !now.has_called {
            return Choice::CallForHelp;
        }
        if n[key::DROPS_CARGO] > 0.0 && now.cargo == Cargo::Own {
            return Choice::DropCargo;
        }
        if gets_away {
            Choice::Flee
        } else if now.hull < n[key::YIELD_HULL] {
            Choice::Surrender
        } else {
            Choice::Fight
        }
    }

    fn plan(&self, pilot: &mut CraftPilot, view: &PilotView<'_>, dice: &mut SimRng) {
        let (n, own) = (view.numbers, &view.own);
        match pilot.choice {
            Choice::Fight | Choice::CallForHelp => {}
            Choice::Surrender => {
                // An escape pod takes no part in a fight, and flies out of its way.
                let is_pod = own.vehicle.record.spared && view.orders.place.is_some();
                pilot.target = None;
                pilot.mode = match is_pod {
                    true => mode::FORM_UP,
                    false => mode::WAIT,
                };
                return;
            }
            Choice::Flee | Choice::DropCargo => {
                pilot.target = None;
                if let Some(way) = away_from_foes(view) {
                    let way = scale(way, view.rules.flee_m).map(f64::from);
                    pilot.mode = mode::FLEE;
                    pilot.away = own.body.pos.past(way).unwrap_or(own.body.pos);
                    return;
                }
            }
        }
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
        let is_busy = matches!(pilot.mode, mode::BREAK | mode::EVADE);
        if !is_new && is_busy && view.now_ms < pilot.until_ms {
            return;
        }
        let evade_ms = n[key::EVADE_TIME] as u64;
        // A pilot who only evaded would never fight.
        let has_fought = pilot.until_ms == 0 || view.now_ms >= pilot.until_ms + evade_ms;
        if evasion(n).is_some_and(|evasion| has_fought && evasion.is_needed(view)) {
            let ahead = own.body.rot.turn_f32([view.rules.flee_m, 0.0, 0.0]);
            pilot.mode = mode::EVADE;
            pilot.until_ms = view.now_ms + evade_ms;
            pilot.away = (own.body.pos)
                .past(ahead.map(f64::from))
                .unwrap_or(own.body.pos);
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
                control: control.unwrap_or_else(Default::default),
                fires: 0,
            };
        }
        if matches!(pilot.mode, mode::BREAK | mode::FLEE | mode::EVADE) {
            let way = pilot.away.minus(own.body.pos);
            let way = evasion(n).map_or(way, |evasion| evasion.swung(way, own.id, view.now_ms));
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

/// How a pilot with the numbers `n` evades. Most pilots do not.
fn evasion(n: &[f32]) -> Option<Evasion> {
    let pattern = n[key::EVADE] as usize;
    (pattern > 0).then(|| Evasion {
        pattern,
        reach_m: n[key::EVADE_REACH],
        angle_deg: n[key::EVADE_ANGLE],
        turn_deg: n[key::EVADE_TURN],
        swing_ms: (n[key::EVADE_SWING] as u64).max(1),
    })
}

/// The direction that leads away from the enemies, with the length 1. Those that are close
/// count most.
fn away_from_foes(view: &PilotView<'_>) -> Option<Vec3> {
    let mut away = [0.0; 3];
    let mut has_foe = false;
    for foe in (view.others.iter()).filter(|craft| craft.is_foe && !craft.is_disabled) {
        let way = view.own.body.pos.minus(foe.body.pos);
        let far = fmax(length(way), 1.0);
        away = add(away, scale(way, 1.0 / (far * far)));
        has_foe = true;
    }
    let far = length(away);
    // Enemies on opposite sides leave no direction, and the ship flies straight on.
    let ahead = view.own.body.rot.turn_f32([1.0, 0.0, 0.0]);
    has_foe.then(|| match far > f32::MIN_POSITIVE {
        true => scale(away, 1.0 / far),
        false => ahead,
    })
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
