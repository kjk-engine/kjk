//! Settings schema, tuning resource, and shared per-frame lock state for
//! controller aim assist.
//!
//! The aim-assist scan, debug drawing, and stick-assist math live in
//! `game_action_hud::aim_assist`. Keeping the pure settings metadata and data
//! structs here lets `settings` and `sim_host` build with or without the
//! `combat-action` feature.

use bevy::prelude::*;

pub const ON: &str = ui::screens::options::AIM_ASSIST;
pub const HIP_RANGE: &str = ui::screens::options::AIM_HIP_RANGE;
pub const ADS_RANGE: &str = ui::screens::options::AIM_ADS_RANGE;
pub const INNER_CONE: &str = ui::screens::options::AIM_INNER_CONE;
pub const OUTER_CONE: &str = ui::screens::options::AIM_OUTER_CONE;
pub const ADS_OUTER_CONE: &str = ui::screens::options::AIM_ADS_OUTER_CONE;
pub const HIP_FRICTION: &str = ui::screens::options::AIM_HIP_FRICTION;
pub const FRICTION: &str = ui::screens::options::AIM_FRICTION;
pub const HIP_ROTATIONAL: &str = ui::screens::options::AIM_HIP_ROTATIONAL;
pub const ROTATIONAL: &str = ui::screens::options::AIM_ROTATIONAL;
pub const SNAP: &str = ui::screens::options::AIM_SNAP;
pub const SNAP_RANGE: &str = ui::screens::options::AIM_SNAP_RANGE;
pub const SNAP_STRENGTH: &str = ui::screens::options::AIM_SNAP_STRENGTH;
pub const HEAD_BIAS: &str = ui::screens::options::AIM_HEAD_BIAS;
pub const DEBUG: &str = ui::screens::options::AIM_DEBUG;
pub const APPLIES: &str = ui::screens::options::AIM_APPLIES;
pub const FORCE_LEVEL: &str = ui::screens::options::AIM_FORCE_LEVEL;
pub const PRESET: &str = ui::screens::options::AIM_PRESET;

/// Every tuning value of aim assist, read from the settings.
#[derive(Resource, Debug, Clone, Copy, PartialEq)]
pub struct AimAssistTune {
    pub on: bool,
    pub hip: Tier,
    pub ads: Tier,
    pub inner_cone: f32,
    pub snap_seconds: f32,
    pub snap_range: f32,
    pub snap_strength: f32,
    pub head_bias: f32,
    pub debug: bool,
    pub blaster: bool,
    pub force: bool,
    pub melee: bool,
    pub force_ads: bool,
}

/// What one tier of aim assist does: the hip's, or the sights'.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tier {
    pub range: f32,
    pub outer_cone: f32,
    pub friction: f32,
    pub rotation: f32,
}

impl AimAssistTune {
    pub fn tier(&self, raised: bool) -> Tier {
        if raised { self.ads } else { self.hip }
    }

    pub fn read<'a>(value: impl Fn(&str) -> Option<&'a str>) -> AimAssistTune {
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
            hip: Tier {
                range: number(HIP_RANGE, 1.0, 100.0),
                outer_cone: number(OUTER_CONE, 0.5, 45.0),
                friction: number(HIP_FRICTION, 0.1, 1.0),
                rotation: number(HIP_ROTATIONAL, 0.0, 1.0),
            },
            ads: Tier {
                range: number(ADS_RANGE, 1.0, 200.0),
                outer_cone: number(ADS_OUTER_CONE, 0.5, 45.0).max(inner_cone),
                friction: number(FRICTION, 0.1, 1.0),
                rotation: number(ROTATIONAL, 0.0, 1.0),
            },
            inner_cone,
            snap_seconds: number(SNAP, 0.0, 1.0),
            snap_range: number(SNAP_RANGE, 1.0, 200.0),
            snap_strength: number(SNAP_STRENGTH, 0.0, 1.0),
            head_bias: number(HEAD_BIAS, 0.0, 1.0),
            debug: text(DEBUG) == "true",
            blaster: applies.0,
            force: applies.1,
            melee: applies.2,
            force_ads: text(FORCE_LEVEL).trim() == "ads",
        }
    }

    pub fn helps(&self, channelling: bool, (blaster, melee): (bool, bool)) -> bool {
        if channelling {
            self.force
        } else {
            (blaster && self.blaster) || (melee && self.melee)
        }
    }
}

impl Default for AimAssistTune {
    fn default() -> AimAssistTune {
        AimAssistTune::read(|_| None)
    }
}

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

pub const DEFAULTS: [(&str, &str); 18] = [
    (ON, "true"),
    (APPLIES, "all"),
    (FORCE_LEVEL, "hip"),
    (PRESET, "default"),
    (HIP_RANGE, "10"),
    (ADS_RANGE, "50"),
    (INNER_CONE, "4"),
    (OUTER_CONE, "12"),
    (ADS_OUTER_CONE, "8"),
    (HIP_FRICTION, "0.75"),
    (FRICTION, "0.6"),
    (HIP_ROTATIONAL, "0.2"),
    (ROTATIONAL, "0.35"),
    (SNAP, "0.25"),
    (SNAP_RANGE, "30"),
    (SNAP_STRENGTH, "0"),
    (HEAD_BIAS, "0"),
    (DEBUG, "false"),
];

const PRESET_KEYS: [&str; 12] = [
    HIP_RANGE,
    OUTER_CONE,
    HIP_FRICTION,
    HIP_ROTATIONAL,
    ADS_RANGE,
    INNER_CONE,
    ADS_OUTER_CONE,
    FRICTION,
    ROTATIONAL,
    SNAP_STRENGTH,
    SNAP,
    SNAP_RANGE,
];

const PRESETS: [(&str, [&str; 12]); 5] = [
    (
        "default",
        [
            "10", "12", "0.75", "0.2", "50", "4", "8", "0.6", "0.35", "0", "0.25", "30",
        ],
    ),
    (
        "cod",
        [
            "10", "12", "1", "0", "50", "4", "8", "0.6", "0.35", "0.95", "0.25", "30",
        ],
    ),
    (
        "high",
        [
            "15", "15", "0.65", "0.5", "50", "6", "10", "0.4", "0.75", "0.5", "0.25", "40",
        ],
    ),
    (
        "low",
        [
            "8", "10", "0.85", "0.15", "30", "3", "7", "0.65", "0.25", "0", "0.15", "20",
        ],
    ),
    (
        "sensitivity",
        [
            "10", "8", "0.75", "0", "50", "4", "6", "0.6", "0", "0", "0", "30",
        ],
    ),
];

pub fn preset_values(name: &str) -> Option<[(&'static str, &'static str); 12]> {
    let (_, values) = PRESETS.iter().find(|(preset, _)| *preset == name)?;
    Some(std::array::from_fn(|i| (PRESET_KEYS[i], values[i])))
}

pub fn in_preset(key: &str) -> bool {
    PRESET_KEYS.contains(&key)
}

pub fn preset_named<'a>(value: impl Fn(&str) -> Option<&'a str>) -> &'static str {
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

pub const TUNING_KEYS: [&str; 17] = [
    APPLIES,
    FORCE_LEVEL,
    PRESET,
    HIP_RANGE,
    OUTER_CONE,
    HIP_FRICTION,
    HIP_ROTATIONAL,
    ADS_RANGE,
    INNER_CONE,
    ADS_OUTER_CONE,
    FRICTION,
    ROTATIONAL,
    SNAP,
    SNAP_RANGE,
    SNAP_STRENGTH,
    HEAD_BIAS,
    DEBUG,
];

pub const HIP_KEYS: [&str; 4] = [HIP_RANGE, OUTER_CONE, HIP_FRICTION, HIP_ROTATIONAL];

pub const ADS_KEYS: [&str; 8] = [
    ADS_RANGE,
    INNER_CONE,
    ADS_OUTER_CONE,
    FRICTION,
    ROTATIONAL,
    SNAP_STRENGTH,
    SNAP,
    SNAP_RANGE,
];

/// The enemy aim assist helps with this frame, as `scan` found it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AimLockTarget {
    pub index: u32,
    pub to: Vec2,
    pub want: Vec2,
    pub drift: Vec2,
    pub sticky: f32,
    pub point: Vec3,
    pub eye: Vec3,
    pub distance: f32,
    pub chest: Vec3,
}

/// Shared aim-assist target state written by `game_action_hud::aim_assist::scan`.
#[derive(Resource, Debug, Default, Clone, Copy, PartialEq)]
pub struct AimLock {
    pub lock: Option<AimLockTarget>,
    pub snap_left: f32,
    pub engaged: f32,
    pub range: f32,
    pub camera: Option<(Vec3, Vec3)>,
    pub raised: bool,
}

impl AimLock {
    pub fn seen_from(mut self, pitch: f32, yaw: f32) -> AimLock {
        use sim::combat::mind::turn;
        if let Some(lock) = self.lock.as_mut() {
            lock.to = Vec2::new(turn(yaw, lock.want.y), turn(lock.want.x, pitch));
        }
        self
    }
}

/// Direct function hook registered by `game_action_hud::aim_assist::AimAssistPlugin`
/// so `sim_host::PlayerInput::read` applies aim assist without `game` depending
/// on `game_action_hud`.
#[derive(Resource, Clone, Copy)]
pub struct AimAssistApply(pub fn(Vec2, f32, f32, &AimLock, &AimAssistTune, f32) -> Vec2);
