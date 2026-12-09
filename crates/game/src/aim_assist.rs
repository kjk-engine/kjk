//! Aim assist for a controller with a gun in hand, a held Force power under
//! way, or a melee weapon drawn for a fight.
//!
//! Aim assist helps a player who aims with a controller's right stick. It
//! never helps the mouse. It works at two tiers. A blaster is helped at the
//! hip's tier and, raised to its sights, at the ADS tier. A held Force power
//! (a channel: lightning, drain) is helped at the hip's tier, or at the ADS
//! tier, as a gun raised to its sights, if "Force Aim Assist Level" says so
//! (`FORCE_LEVEL`). The powers reach 15 metres, nearer the hip's range than
//! the sights', and the sights' snap would pull the camera as each starts. A melee weapon (a blade, a stun baton or the fists) drawn
//! for a fight is helped at the hip's tier. The page's "Aim assist applies
//! to" chooses any mix of the three (`APPLIES`): all three by
//! default. It has three parts, each tuned on the controller options' Aim
//! Assist Tuning page (`AimAssistTune`).
//!
//! * Friction. While the reticle is over or near an enemy, the right stick
//!   turns the view slower, so the reticle stays on the enemy and does not
//!   overshoot it.
//! * Magnetism. While the player pushes either stick, the view follows an
//!   enemy that moves across it (or that the player strafes past), and is
//!   drawn gently toward it.
//! * The sights' snap. As the player raises the gun to aim down its sights,
//!   the view is drawn toward an enemy close to the reticle for a moment.
//!
//! The view is never turned while both sticks rest. A player who pushes the
//! right stick hard away from the enemy turns away with no assist at all.
//!
//! Each frame, after the camera has moved, `scan` picks the enemy to help
//! with (`AimLock`). On the next frame `assist` changes the stick's turn as
//! play reads it (`sim_host::PlayerInput::read`). Every turn it adds is
//! worked out from the frame's time, so the assist is as strong at 30
//! frames a second as at 144.

use bevy::prelude::*;

use crate::lifecycle_view::SceneCamera;
use crate::pad::{Actions, Device};
use crate::sim_host::{OwnSeat, PresentedDoors, PresentedSnapshot, SceneSwap};

/// The setting that turns aim assist on or off (on while unset).
pub(crate) const ON: &str = ui::screens::options::AIM_ASSIST;
/// The farthest an enemy is helped with while the gun is fired from the
/// hip (metres).
pub(crate) const HIP_RANGE: &str = ui::screens::options::AIM_HIP_RANGE;
/// The farthest an enemy is helped with while the gun is raised to aim down
/// its sights (metres).
pub(crate) const ADS_RANGE: &str = ui::screens::options::AIM_ADS_RANGE;
/// The inner cone round the reticle (degrees), in which the sights' snap
/// works.
pub(crate) const INNER_CONE: &str = ui::screens::options::AIM_INNER_CONE;
/// The outer cone round the reticle (degrees), in which an enemy is found
/// and magnetism works.
pub(crate) const OUTER_CONE: &str = ui::screens::options::AIM_OUTER_CONE;
/// How fast the right stick turns the view while the reticle is over an
/// enemy, as a share of its usual speed.
pub(crate) const FRICTION: &str = ui::screens::options::AIM_FRICTION;
/// How strongly the view follows and is drawn to an enemy (0 to 1).
pub(crate) const MAGNETISM: &str = ui::screens::options::AIM_MAGNETISM;
/// How long the sights' snap lasts (seconds, 0 for none).
pub(crate) const SNAP: &str = ui::screens::options::AIM_SNAP;
/// The farthest an enemy can be for the sights' snap to draw the view onto it
/// (metres). Friction and magnetism reach as far as `ADS_RANGE`.
pub(crate) const SNAP_RANGE: &str = ui::screens::options::AIM_SNAP_RANGE;
/// Where on an enemy the assist aims, from the chest (0) to the head (1).
pub(crate) const HEAD_BIAS: &str = ui::screens::options::AIM_HEAD_BIAS;
/// Whether the cones, the friction zone and the enemy found are drawn.
pub(crate) const DEBUG: &str = ui::screens::options::AIM_DEBUG;
/// What aim assist helps: `all` (a blaster, a held Force power and a melee
/// weapon, the default), two of them (`both` for a blaster and a Force
/// power, `blaster_melee`, `force_melee`) or one alone (`applies_to`).
pub(crate) const APPLIES: &str = ui::screens::options::AIM_APPLIES;
/// The tier a held Force power is helped at: `hip` (the default), as a gun
/// fired from the hip, or `ads`, as a gun raised to its sights
/// (`AimAssistTune::force_ads`).
pub(crate) const FORCE_LEVEL: &str = ui::screens::options::AIM_FORCE_LEVEL;

/// Every tuning value of aim assist, read from the settings. The settings'
/// defaults are `DEFAULTS`.
#[derive(Resource, Debug, Clone, Copy, PartialEq)]
pub struct AimAssistTune {
    pub on: bool,
    /// Metres (`HIP_RANGE`).
    pub max_range_hip: f32,
    /// Metres (`ADS_RANGE`).
    pub max_range_ads: f32,
    /// Degrees (`INNER_CONE`).
    pub inner_cone: f32,
    /// Degrees (`OUTER_CONE`).
    pub outer_cone: f32,
    /// A share of the stick's turn, 1 for no friction (`FRICTION`).
    pub friction: f32,
    /// 0 to 1, 0 for no magnetism (`MAGNETISM`).
    pub magnetism: f32,
    /// Seconds, 0 for no snap (`SNAP`).
    pub snap_seconds: f32,
    /// Metres (`SNAP_RANGE`).
    pub snap_range: f32,
    /// 0 (the chest) to 1 (the head) (`HEAD_BIAS`).
    pub head_bias: f32,
    pub debug: bool,
    /// Whether a blaster in hand is helped (`APPLIES` names it).
    pub blaster: bool,
    /// Whether a held Force power under way is helped (`APPLIES` names it).
    pub force: bool,
    /// Whether a melee weapon drawn for a fight is helped, at the hip's
    /// tier (`APPLIES` names it).
    pub melee: bool,
    /// Whether a held Force power is helped at the ADS tier, not the hip's
    /// (`FORCE_LEVEL`).
    pub force_ads: bool,
}

/// Each setting of aim assist and its default, after Battlefield and Call of
/// Duty (neither publishes its numbers): a strong slowdown on an enemy
/// (friction), a strong pull along with one that moves (magnetism, their
/// sticky or rotational aim) and a firm snap down the sights. Aim assist is
/// on. It helps with an enemy up to 10 metres away from the hip and up to
/// 50 metres away down the sights, and the sights' snap draws the view onto
/// one up to 30 metres away.
pub(crate) const DEFAULTS: [(&str, &str); 14] = [
    (ON, "true"),
    (APPLIES, "all"),
    (FORCE_LEVEL, "hip"),
    (PRESET, "default"),
    (HIP_RANGE, "10"),
    (ADS_RANGE, "50"),
    (INNER_CONE, "4"),
    (OUTER_CONE, "12"),
    (FRICTION, "0.5"),
    (MAGNETISM, "0.5"),
    (SNAP, "0.25"),
    (SNAP_RANGE, "30"),
    (HEAD_BIAS, "0"),
    (DEBUG, "false"),
];

/// The setting naming the aim assist preset the tuning matches (`PRESETS`),
/// `custom` when none does. Setting it sets the preset's values.
pub(crate) const PRESET: &str = ui::screens::options::AIM_PRESET;

/// The settings a preset sets.
const PRESET_KEYS: [&str; 8] = [
    HIP_RANGE, ADS_RANGE, INNER_CONE, OUTER_CONE, FRICTION, MAGNETISM, SNAP, SNAP_RANGE,
];

/// Aim assist's presets, each its values of `PRESET_KEYS` in order.
/// Default is `DEFAULTS`. High helps further away, in wider cones, with
/// more friction, magnetism and a farther snap. Low helps nearer, in narrower
/// cones, with less of each and a shorter, nearer snap. Just Sensitivity only slows
/// the stick over an enemy (the friction), with no magnetism and no snap.
const PRESETS: [(&str, [&str; 8]); 4] = [
    (
        "default",
        ["10", "50", "4", "12", "0.5", "0.5", "0.25", "30"],
    ),
    ("high", ["15", "50", "6", "15", "0.4", "0.75", "0.25", "40"]),
    ("low", ["8", "30", "3", "10", "0.65", "0.25", "0.15", "20"]),
    (
        "sensitivity",
        ["10", "50", "4", "12", "0.5", "0", "0", "30"],
    ),
];

/// The settings preset `name` sets (none for `custom` or a name no preset
/// has).
pub(crate) fn preset_values(name: &str) -> Option<[(&'static str, &'static str); 8]> {
    let (_, values) = PRESETS.iter().find(|(preset, _)| *preset == name)?;
    Some(std::array::from_fn(|i| (PRESET_KEYS[i], values[i])))
}

/// Whether `key` is one a preset sets (moving it names the preset again).
pub(crate) fn in_preset(key: &str) -> bool {
    PRESET_KEYS.contains(&key)
}

/// The preset the tuning as `value` reads it matches, `custom` when none
/// does. An unset value reads as its default.
pub(crate) fn preset_named<'a>(value: impl Fn(&str) -> Option<&'a str>) -> &'static str {
    let read = |key: &str| {
        value(key)
            .or_else(|| {
                DEFAULTS
                    .iter()
                    .find(|(name, _)| *name == key)
                    .map(|(_, default)| *default)
            })
            .and_then(|text| text.trim().parse::<f32>().ok())
    };
    PRESETS
        .iter()
        .find(|(_, values)| {
            PRESET_KEYS.iter().zip(values).all(|(key, wanted)| {
                read(key)
                    .zip(wanted.parse::<f32>().ok())
                    .is_some_and(|(set, wanted)| (set - wanted).abs() < 1e-3)
            })
        })
        .map_or("custom", |(name, _)| name)
}

/// The settings the Aim Assist Tuning page's Default button puts back.
pub(crate) const TUNING_KEYS: [&str; 13] = [
    APPLIES,
    FORCE_LEVEL,
    PRESET,
    HIP_RANGE,
    ADS_RANGE,
    INNER_CONE,
    OUTER_CONE,
    FRICTION,
    MAGNETISM,
    SNAP,
    SNAP_RANGE,
    HEAD_BIAS,
    DEBUG,
];

impl Default for AimAssistTune {
    fn default() -> AimAssistTune {
        AimAssistTune::read(|_| None)
    }
}

impl AimAssistTune {
    /// The tuning `value` gives for each setting, the default (`DEFAULTS`)
    /// for one it has not or that is not a number.
    pub(crate) fn read<'a>(value: impl Fn(&str) -> Option<&'a str>) -> AimAssistTune {
        let text = |key: &str| {
            value(key).unwrap_or_else(|| {
                DEFAULTS
                    .iter()
                    .find(|(name, _)| *name == key)
                    .map_or("", |(_, default)| default)
            })
        };
        let number = |key: &str, low: f32, high: f32| {
            let default = DEFAULTS
                .iter()
                .find(|(name, _)| *name == key)
                .and_then(|(_, default)| default.parse::<f32>().ok())
                .unwrap_or(low);
            text(key)
                .trim()
                .parse::<f32>()
                .ok()
                .filter(|number| number.is_finite())
                .unwrap_or(default)
                .clamp(low, high)
        };
        let inner_cone = number(INNER_CONE, 0.5, 30.0);
        let applies = applies_to(text(APPLIES).trim());
        AimAssistTune {
            on: text(ON) != "false",
            max_range_hip: number(HIP_RANGE, 1.0, 100.0),
            max_range_ads: number(ADS_RANGE, 1.0, 200.0),
            inner_cone,
            outer_cone: number(OUTER_CONE, 0.5, 45.0).max(inner_cone),
            friction: number(FRICTION, 0.1, 1.0),
            magnetism: number(MAGNETISM, 0.0, 1.0),
            snap_seconds: number(SNAP, 0.0, 1.0),
            snap_range: number(SNAP_RANGE, 1.0, 200.0),
            head_bias: number(HEAD_BIAS, 0.0, 1.0),
            debug: text(DEBUG) == "true",
            blaster: applies.0,
            force: applies.1,
            melee: applies.2,
            force_ads: text(FORCE_LEVEL).trim() == "ads",
        }
    }

    /// Whether aim assist helps the player now: during a held Force power
    /// (`channelling`) as `force` says, whatever is in hand; otherwise with a
    /// blaster in hand (`blaster`) as `blaster` says, or with a melee weapon
    /// drawn for a fight (`melee`) as `melee` says.
    pub(crate) fn helps(&self, channelling: bool, (blaster, melee): (bool, bool)) -> bool {
        if channelling {
            self.force
        } else {
            (blaster && self.blaster) || (melee && self.melee)
        }
    }
}

/// What a setting of "Aim assist applies to" helps: a blaster, a held Force
/// power, a melee weapon. A setting it does not know is the default
/// (`all`: all three).
fn applies_to(setting: &str) -> (bool, bool, bool) {
    match setting {
        "both" => (true, true, false),
        "blaster_melee" => (true, false, true),
        "force_melee" => (false, true, true),
        "blaster" => (true, false, false),
        "force" => (false, true, false),
        "melee" => (false, false, true),
        _ => (true, true, true),
    }
}

/// The enemy aim assist helps with this frame, as `scan` found it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Lock {
    /// The enemy's number among the area's objects.
    pub index: u32,
    /// The turn that puts the reticle on the point aimed at (degrees, to
    /// the right and down, as `pad::Actions::turn` takes them).
    pub to: Vec2,
    /// The look (pitch down and yaw to the left, degrees, as
    /// `sim_host::Look` holds them) that puts the reticle on the point
    /// aimed at. The camera follows the sim, a tick or more behind the
    /// look the stick turns. Play measures what is left of the turn from
    /// its own look, so a turn already made is not made again
    /// (`AimLock::seen_from`).
    pub want: Vec2,
    /// How far the enemy's chest moved across the view since the frame
    /// before, because it moved or the player did (degrees, as `to`). It is
    /// zero on the first frame an enemy is found.
    pub drift: Vec2,
    /// How far out from the reticle the friction zone reaches (degrees):
    /// the enemy's body as it looks from here, and at least the inner
    /// cone.
    pub sticky: f32,
    /// The point aimed at and where the line of sight starts (the game's
    /// space, metres), for the debug drawing.
    pub point: Vec3,
    pub eye: Vec3,
    /// Metres from the eye to the point aimed at.
    pub distance: f32,
    /// The enemy's chest (the game's space, metres), whose motion is
    /// `drift`.
    pub chest: Vec3,
}

/// What aim assist works with in play: the enemy found, and how long the
/// sights' snap has left (seconds). `range` and `cone` are what the scan
/// used, for the debug drawing.
#[derive(Resource, Debug, Default, Clone, Copy, PartialEq)]
pub(crate) struct AimLock {
    pub lock: Option<Lock>,
    pub snap_left: f32,
    /// How far the hip's help has come in on this enemy, 0 to 1, eased in and
    /// out (`ENGAGE_SECONDS`). Down the sights it is always whole.
    pub engaged: f32,
    /// The range the scan used (metres): the hip's or the sights'.
    pub range: f32,
    /// Where the scene's camera stood and looked (the game's space).
    pub camera: Option<(Vec3, Vec3)>,
    /// The gun is raised to aim down its sights. From the hip, friction and
    /// magnetism are weaker (`HIP_STRENGTH`).
    pub raised: bool,
}

impl AimLock {
    /// This lock with the turn to the point aimed at measured from `look`
    /// (pitch and yaw, degrees), the look play has now, in place of the
    /// camera's (`Lock::want`).
    pub(crate) fn seen_from(mut self, pitch: f32, yaw: f32) -> AimLock {
        use sim::combat::mind::turn;
        if let Some(lock) = self.lock.as_mut() {
            lock.to = Vec2::new(turn(yaw, lock.want.y), turn(lock.want.x, pitch));
        }
        self
    }
}

/// How strong friction and magnetism are with the gun fired from the hip, as
/// a share of their strength down the sights: the hip has a wider look
/// and a closer enemy, and full help there pulls the view too hard.
pub(crate) const HIP_STRENGTH: f32 = 0.6;

/// How long the hip's help takes to come in fully on an enemy once found
/// (seconds). It starts at nothing and eases in, so the moment the enemy
/// is found is not felt.
const ENGAGE_SECONDS: f32 = 0.4;

/// How far the right stick must be pushed (0 to 1) for a push away from the
/// enemy to switch magnetism and friction off.
const OVERRIDE_PUSH: f32 = 0.5;

/// A push counts as away from the enemy when the cosine of the angle
/// between it and the way to the enemy is below this (about 100 degrees
/// apart or more).
const OVERRIDE_DOT: f32 = -0.17;

/// How fast magnetism at full strength closes the gap to the point aimed at
/// (a share of the gap each second, as the rate of an exponential decay).
const PULL_RATE: f32 = 4.0;

/// How much of the gap the sights' snap closes over its whole time, as the
/// rate of an exponential decay times the snap's length.
const SNAP_RATE: f32 = 6.0;

/// The most a target may seem to move across the view in one frame and
/// still be followed (degrees). A larger jump is a new target or a camera
/// cut, not motion.
const MOST_DRIFT: f32 = 6.0;

/// The weights of the score that picks among enemies in the outer cone:
/// how close to the reticle first, how close to the player second.
const ANGLE_WEIGHT: f32 = 0.7;
const DISTANCE_WEIGHT: f32 = 0.3;

/// How far up its body an enemy's chest and head are, as a share of its
/// height.
const CHEST_SHARE: f32 = 0.62;
const HEAD_SHARE: f32 = 0.9;

/// How far round the middle of an enemy's head the reticle counts as on
/// the head (metres). With the reticle there, aim assist aims at the head
/// whatever the aim point setting says.
const HEAD_RADIUS: f32 = 0.15;

/// The stick's turn this frame with aim assist applied.
///
/// `stick` is the right stick's turn (degrees, to the right and down).
/// `push` is how far the right stick is pushed (0 to 1). `moving` is
/// whether the player moves the character. `dt` is the frame's time
/// (seconds).
pub(crate) fn assist(
    stick: Vec2,
    push: f32,
    moving: bool,
    aim: &AimLock,
    tune: &AimAssistTune,
    dt: f32,
) -> Vec2 {
    let Some(lock) = aim.lock else {
        return stick;
    };
    let angle = lock.to.length();
    // A hard push away from the enemy: no assist at all.
    let away = push >= OVERRIDE_PUSH
        && stick != Vec2::ZERO
        && lock.to != Vec2::ZERO
        && stick.normalize().dot(lock.to.normalize()) < OVERRIDE_DOT;
    if away {
        return stick;
    }
    let mut turn = stick;
    // From the hip, friction and magnetism are weaker (`HIP_STRENGTH`), and
    // come in gradually on an enemy just found (`AimLock::engaged`).
    let strength = if aim.raised {
        1.0
    } else {
        HIP_STRENGTH * aim.engaged.clamp(0.0, 1.0)
    };
    let friction = 1.0 - (1.0 - tune.friction) * strength;
    let magnetism = tune.magnetism * strength;
    // Friction: strongest with the reticle on the point, none at the edge
    // of the zone. From the hip it fades out on a smooth curve, flat at
    // both ends, so the stick slows without a felt edge.
    if angle <= lock.sticky && lock.sticky > 0.0 {
        let out = (angle / lock.sticky).clamp(0.0, 1.0);
        let out = if aim.raised {
            out * out
        } else {
            out * out * (3.0 - 2.0 * out)
        };
        turn *= friction + (1.0 - friction) * out;
    }
    // Magnetism and the snap only move the view while a stick is pushed.
    if push <= 0.0 && !moving {
        return turn;
    }
    if magnetism > 0.0 && angle <= tune.outer_cone {
        turn += lock.drift * magnetism;
        if angle > 0.0 {
            let left = pulled(angle, tune.outer_cone, PULL_RATE * magnetism, dt);
            turn += lock.to * (1.0 - left / angle);
        }
    }
    // The snap draws the view only onto an enemy within its own range
    // (`SNAP_RANGE`), nearer than friction and magnetism reach.
    if aim.snap_left > 0.0
        && tune.snap_seconds > 0.0
        && angle <= tune.inner_cone
        && lock.distance <= tune.snap_range
    {
        let envelope = (aim.snap_left / tune.snap_seconds).clamp(0.0, 1.0);
        let rate = SNAP_RATE / tune.snap_seconds * envelope;
        turn += lock.to * (1.0 - (-rate * dt).exp());
    }
    turn
}

/// The angle left to the point aimed at after `dt` seconds of magnetism,
/// from `angle` degrees. Magnetism closes the gap at `rate` times itself
/// each second, fading to nothing at the edge of the cone (`cone`
/// degrees): the angle `a` falls as `-rate * a * (1 - a / cone)`. This is
/// that fall's exact solution, so a second of it in many short frames ends
/// where it does in a few long ones.
fn pulled(angle: f32, cone: f32, rate: f32, dt: f32) -> f32 {
    if angle >= cone {
        return angle;
    }
    1.0 / ((1.0 / angle - 1.0 / cone) * (rate * dt).exp() + 1.0 / cone)
}

/// How far from its place in the newest tick `entity` is drawn this frame
/// (metres, the game's space), as play draws it (`View::drawn_origin`).
/// Nothing without the view, for a body not drawn, or for one drawn further
/// than `MOST_BLEND` metres away (put somewhere new, not walking).
fn lag(view: Option<&crate::play_view::View>, entity: &sim::EntityState) -> Vec3 {
    let drawn = view.and_then(|view| view.drawn_origin(entity.id));
    match (drawn, entity.player.as_ref()) {
        (Some(drawn), Some(player)) => {
            let lag = (Vec3::from_array(drawn) - Vec3::from_array(player.origin)) * collision::UNIT;
            if lag.length() <= MOST_BLEND {
                lag
            } else {
                Vec3::ZERO
            }
        }
        _ => Vec3::ZERO,
    }
}

/// The furthest a body may be drawn from its newest place and still be
/// followed there (metres).
const MOST_BLEND: f32 = 2.0;

/// The pitch (down) and the yaw (to the left) of `d` (the game's space), in
/// degrees, as the view's angles are.
fn angles(d: Vec3) -> (f32, f32) {
    use collision::trig::atan2_deg;
    let flat = d.truncate().length();
    (atan2_deg(-d.z, flat), atan2_deg(d.y, d.x))
}

/// The things `scan` reads of play.
#[derive(bevy::ecs::system::SystemParam)]
pub(crate) struct Scene<'w, 's> {
    presented: Option<Res<'w, PresentedSnapshot>>,
    own: Option<Res<'w, OwnSeat>>,
    swap: Option<Res<'w, SceneSwap>>,
    doors: Option<Res<'w, PresentedDoors>>,
    actions: Option<Res<'w, Actions>>,
    tune: Option<Res<'w, AimAssistTune>>,
    view: Option<Res<'w, crate::play_view::View>>,
    cameras: Query<'w, 's, (&'static GlobalTransform, &'static Camera), SceneCamera>,
    time: Res<'w, Time>,
}

/// What `scan` keeps from frame to frame: the enemy found the frame before
/// and the angles of its point from the player, and whether the gun was
/// raised.
#[derive(Default)]
pub(crate) struct Kept {
    last: Option<(u32, (f32, f32))>,
    raised: bool,
    /// The enemy the hip's help is coming in on and how far, 0 to 1, before
    /// easing (`AimLock::engaged`).
    engaging: Option<(u32, f32)>,
}

/// Finds the enemy aim assist helps with (`AimLock`). It needs aim assist
/// on, a controller being played with, and a living character holding a
/// blaster. Each hostile creature within range and inside the outer cone
/// that the player can see is scored: how close to the reticle first, how
/// close to the player second. The lowest score wins.
pub(crate) fn scan(scene: Scene, mut aim: ResMut<AimLock>, mut kept: Local<Kept>) {
    let dt = scene.time.delta_secs();
    let tune = scene
        .tune
        .as_deref()
        .copied()
        .unwrap_or_else(AimAssistTune::default);
    let found = find(&scene, &tune, &mut kept, dt);
    match found {
        Some((lock, range, camera, raised)) => {
            // The gun raised just now: the sights' snap starts.
            if raised && !kept.raised {
                aim.snap_left = tune.snap_seconds;
            } else {
                aim.snap_left = (aim.snap_left - dt).max(0.0);
            }
            if !raised {
                aim.snap_left = 0.0;
            }
            // The hip's help comes in over `ENGAGE_SECONDS` on an enemy found,
            // and drains away as fast while none is, so an enemy lost for a
            // moment and found again does not start from nothing. A new enemy
            // starts from nothing.
            let step = dt / ENGAGE_SECONDS;
            kept.engaging = match (lock, kept.engaging) {
                (Some(lock), Some((index, share))) if index == lock.index => {
                    Some((index, (share + step).min(1.0)))
                }
                (Some(lock), _) => Some((lock.index, step.min(1.0))),
                (None, Some((index, share))) => {
                    Some((index, share - step)).filter(|(_, share)| *share > 0.0)
                }
                (None, None) => None,
            };
            let share = kept.engaging.map_or(0.0, |(_, share)| share);
            aim.engaged = share * share * (3.0 - 2.0 * share);
            kept.raised = raised;
            aim.lock = lock;
            aim.raised = raised;
            aim.range = range;
            aim.camera = Some(camera);
        }
        None => {
            *aim = AimLock::default();
            kept.last = None;
            kept.engaging = None;
            kept.raised = false;
        }
    }
}

/// What `scan` finds: the enemy (if any), the range used, the camera's
/// place and forward, and whether the gun is raised. `None` while aim
/// assist does not apply at all.
type Found = (Option<Lock>, f32, (Vec3, Vec3), bool);

fn find(scene: &Scene, tune: &AimAssistTune, kept: &mut Kept, dt: f32) -> Option<Found> {
    let actions = scene.actions.as_deref()?;
    if !tune.on || !matches!(actions.device, Device::Pad(_)) || dt <= 0.0 {
        return None;
    }
    let presented = scene.presented.as_deref()?;
    let seat = scene.own.as_deref()?.0;
    let swap = scene.swap.as_ref()?;
    let snapshot = presented.0.current();
    let level = &swap.level;
    let me = snapshot.standing(seat)?;
    // A held Force power under way (a channel: lightning, drain) is helped
    // whatever is in hand, at the tier "Force Aim Assist Level" names.
    let channelling = me
        .fighter
        .as_ref()
        .is_some_and(|fighter| fighter.force.channel.is_some());
    // Otherwise a blaster is helped at the hip and down its sights, and a
    // melee weapon (a blade, a stun baton or the fists) drawn for a fight
    // at the hip's tier: it is never raised. The Aim Assist Tuning page's
    // "Aim assist applies to" chooses which of the three are helped
    // (`AimAssistTune::helps`).
    let instances = sim::Instances::in_snapshot(level, snapshot);
    let blaster = crate::sim_host::InHand::of(snapshot, level, seat).blaster;
    let melee = !blaster
        && me.fighter.as_ref().is_some_and(|fighter| {
            fighter.alive() && crate::weapons::armed(fighter, snapshot.time_ms as f64, false, true)
        });
    if !tune.helps(channelling, (blaster, melee)) {
        return None;
    }
    let player = me.player.as_ref()?;
    // The look that made the camera. The camera is built from the view as
    // drawn, blended between ticks, not the newest tick's: the newest
    // tick's command is moved by how far the drawn view is from that
    // tick's view. Taken from the newest tick alone, the aim was off by a
    // share of a tick's turn that changed every frame while the view
    // turned, and the help stuttered once a tick.
    let command = Vec2::new(
        sim::math::short_to_degrees(player.command_angles[0]),
        sim::math::short_to_degrees(player.command_angles[1]),
    );
    let shown = scene
        .view
        .as_deref()
        .and_then(crate::play_view::View::drawn_view)
        .map_or(command, |drawn| {
            use sim::combat::mind::turn;
            command
                + Vec2::new(
                    turn(drawn[0], player.view[0]),
                    turn(drawn[1], player.view[1]),
                )
        });
    // The point the enemy's motion across the view is measured from: the
    // player's eyes, which stay put as the view turns (the crosshair swings
    // round with it).
    // Bodies are drawn between ticks, and the camera follows the drawn body.
    // Every place below is taken where it is drawn, so the aim and the
    // motion measured from it move as smoothly as the picture does, not in
    // steps once a tick.
    let my_lag = lag(scene.view.as_deref(), me);
    let head_of_player =
        Vec3::from_array(sim::combat::mind::eye(player)) * collision::UNIT + my_lag;
    let fighter = me.fighter.as_ref()?;
    // The ADS tier: a held Force power when "Force Aim Assist Level" is ADS
    // (by default it takes the hip's), or a blaster raised to its sights. A melee weapon always takes the hip's.
    let raised = (channelling && tune.force_ads) || (blaster && fighter.shooting.aim_share() > 0.0);
    let range = if raised {
        tune.max_range_ads
    } else {
        tune.max_range_hip
    };
    let (place, _) = scene.cameras.single().ok()?;
    let to_game = crate::scene::game_to_bevy().inverse();
    let camera = (to_game * place.translation(), to_game * *place.forward());
    let eye = Vec3::from_array(sim::combat::mind::crosshair(player)) * collision::UNIT + my_lag;
    let states = scene
        .doors
        .as_deref()
        .and_then(|doors| doors.of(&presented.0, swap));
    let mut best: Option<(f32, Lock)> = None;
    for candidate in sim::target::candidates(level, snapshot, Some(me.id)) {
        if candidate.kind != sim::module::ObjectKind::Creature || candidate.ahead {
            continue;
        }
        let Some(entity) = sim::target::entity(snapshot, candidate.index) else {
            continue;
        };
        // The enemies lock-on takes (`lock_on::enemy`): never a companion.
        if !crate::lock_on::enemy(level, snapshot, &instances, entity) {
            continue;
        }
        let lag = lag(scene.view.as_deref(), entity);
        let chest = Vec3::from_array(candidate.up(CHEST_SHARE)) + lag;
        let head = Vec3::from_array(candidate.up(HEAD_SHARE)) + lag;
        let distance = eye.distance(chest);
        if distance > range {
            continue;
        }
        let Some(to_chest) =
            crate::target_view::camera_turn(chest.to_array(), Some(eye), &scene.cameras)
        else {
            continue;
        };
        if to_chest.length() > tune.outer_cone {
            continue;
        }
        // The point aimed at: toward the head by the bias, or the head
        // itself when the reticle is already on it (the pull toward the
        // critical zone).
        let to_head = crate::target_view::camera_turn(head.to_array(), Some(eye), &scene.cameras)
            .unwrap_or(to_chest);
        let on_head = HEAD_RADIUS.atan2(eye.distance(head).max(0.1)).to_degrees();
        let biased = chest.lerp(head, tune.head_bias);
        let point = if raised {
            if to_head.length() <= on_head {
                head
            } else {
                biased
            }
        } else {
            // From the hip the point moves to the head gradually as the
            // reticle comes within twice the head's size of it, so it does
            // not jump there.
            let near = (2.0 - to_head.length() / on_head.max(0.01)).clamp(0.0, 1.0);
            biased.lerp(head, near * near * (3.0 - 2.0 * near))
        };
        let seen = |at: Vec3| {
            sim::target::in_sight(
                level,
                states.as_deref(),
                eye.to_array(),
                at.to_array(),
                candidate.index,
            )
        };
        // Never through walls or solid cover.
        if !seen(point) && !seen(chest) {
            continue;
        }
        let to = if point == chest {
            to_chest
        } else if point == head {
            to_head
        } else {
            crate::target_view::camera_turn(point.to_array(), Some(eye), &scene.cameras)
                .unwrap_or(to_chest)
        };
        let score =
            ANGLE_WEIGHT * to.length() / tune.outer_cone + DISTANCE_WEIGHT * distance / range;
        let body = (candidate.height * 0.5).max(candidate.radius);
        let sticky = body
            .atan2(distance.max(0.1))
            .to_degrees()
            .max(tune.inner_cone);
        let lock = Lock {
            index: candidate.index,
            to,
            want: Vec2::new(shown.x + to.y, shown.y - to.x),
            drift: Vec2::ZERO,
            chest,
            sticky,
            point,
            eye,
            distance,
        };
        if best.as_ref().is_none_or(|(least, _)| score < *least) {
            best = Some((score, lock));
        }
    }
    let lock = best.map(|(_, mut lock)| {
        // The chest's angles from the player, the frame before's and now:
        // how far it moved across the view.
        let now = angles(lock.chest - head_of_player);
        if let Some((index, before)) = kept.last
            && index == lock.index
        {
            let drift = Vec2::new(
                -sim::combat::mind::turn(now.1, before.1),
                sim::combat::mind::turn(now.0, before.0),
            );
            if drift.length() <= MOST_DRIFT {
                lock.drift = drift;
            }
        }
        kept.last = Some((lock.index, now));
        lock
    });
    if lock.is_none() {
        kept.last = None;
    }
    Some((lock, range, camera, raised))
}

/// Draws what aim assist works with while its debug drawing is on: the
/// inner cone (yellow) and the outer cone (blue) out to the range in use,
/// the line of sight to the point aimed at (green), and the friction zone
/// round that point (red).
pub(crate) fn draw(aim: Res<AimLock>, tune: Option<Res<AimAssistTune>>, mut gizmos: Gizmos) {
    let Some(tune) = tune.filter(|tune| tune.debug && tune.on) else {
        return;
    };
    let Some((camera, forward)) = aim.camera else {
        return;
    };
    let to_bevy = crate::scene::game_to_bevy();
    let at = |p: Vec3| to_bevy * p;
    let forward = forward.normalize_or_zero();
    if forward == Vec3::ZERO {
        return;
    }
    let facing = Quat::from_rotation_arc(Vec3::Z, to_bevy * forward);
    let (side, up) = forward.any_orthonormal_pair();
    let cones = [
        (tune.inner_cone, Color::srgb(1.0, 0.85, 0.2)),
        (tune.outer_cone, Color::srgb(0.3, 0.7, 1.0)),
    ];
    for (cone, color) in cones {
        let centre = camera + forward * aim.range;
        let radius = aim.range * cone.to_radians().tan();
        gizmos.circle(Isometry3d::new(at(centre), facing), radius, color);
        // The cone's edges, from a metre ahead of the camera.
        let near = camera + forward;
        let near_radius = cone.to_radians().tan();
        for edge in [side, -side, up, -up] {
            gizmos.line(
                at(near + edge * near_radius),
                at(centre + edge * radius),
                color,
            );
        }
    }
    if let Some(lock) = aim.lock {
        gizmos.line(at(lock.eye), at(lock.point), Color::srgb(0.2, 1.0, 0.3));
        let radius = lock.distance * lock.sticky.to_radians().tan();
        gizmos.sphere(
            Isometry3d::from_translation(at(lock.point)),
            radius,
            Color::srgb(1.0, 0.3, 0.3),
        );
    }
}

/// Aim assist's systems and resources.
pub struct AimAssistPlugin;

impl Plugin for AimAssistPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<AimLock>()
            .init_resource::<AimAssistTune>()
            .add_systems(
                PostUpdate,
                scan.after(bevy::transform::TransformSystems::Propagate),
            )
            .add_systems(
                PostUpdate,
                draw.after(scan)
                    .run_if(resource_exists::<bevy::gizmos::config::GizmoConfigStore>),
            );
    }
}

/// The probes of aim assist (`kjk sim probes --only "aim assist"`).
#[cfg(feature = "probes")]
pub fn probes() -> sim::probe::Checks {
    probes::checks()
}

#[cfg(feature = "probes")]
mod probes;
