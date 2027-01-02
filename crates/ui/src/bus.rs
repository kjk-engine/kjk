//! UI data bus for declarative layout bindings.
//!
//! `UiDataBus` lives directly on `ViewModel` (`#[serde(default, skip_serializing_if = "UiDataBus::is_empty")]`),
//! keeping all existing UI captures untouched while allowing both built-in
//! `core.*` keys and mod-scoped `mod:<mod_id>:<key>` keys to drive layout
//! controls declaratively via `bind_text`, `bind_progress`, `bind_visible`,
//! `bind_color`, `bind_icon` and `bind_pos`.
//!
//! UI Data Bus v2 (PR 5.3) adds the icon and position values, the
//! `on_right_click`, `on_wheel_up` and `on_wheel_down` events, the
//! `view:<input_id>:<arg>` and `@hud:*` event specs, and the
//! `core.mode.active` and `core.mode.<mod_id>.active` keys that
//! `when_mode_active` controls read.

use std::collections::BTreeMap;

use fmt_odyssey::gui::{Control, Gui, Kind, Rect};
use serde::{Deserialize, Serialize};

use crate::paint::ControlState;
use crate::vm::{HudView, TargetView};

/// Maximum distinct bus keys a single mod may hold at once. UI Data Bus v1
/// allowed 64.
pub const MAX_MOD_BUS_KEYS: usize = 256;

/// The bus key that is true while any switchable combat mode is active. No
/// HUD code reads it to mean that KOTOR's HUD is on (`MODE_KOTOR_HUD_KEY`).
pub const MODE_ACTIVE_KEY: &str = "core.mode.active";

/// The bus key that is true while an active mode provides KOTOR's HUD
/// (`ui.kotor_hud` in `[client].provides`).
pub const MODE_KOTOR_HUD_KEY: &str = "core.mode.kotor_hud";

/// The bus key that is true while an active mode provides KOTOR's controls
/// (`input.kotor_controls` in `[client].provides`).
pub const MODE_KOTOR_CONTROLS_KEY: &str = "core.mode.kotor_controls";

/// The bus key that names the mod whose mode provides KOTOR's HUD. It is
/// absent while no active mode provides it.
pub const MODE_HUD_MOD_KEY: &str = "core.mode.hud_mod";

/// The bus key that holds a copy of the HUD provider's own `in_combat`
/// key. It is absent while no active mode provides KOTOR's HUD, or while
/// the provider has not set `in_combat`.
pub const MODE_IN_COMBAT_KEY: &str = "core.mode.in_combat";

/// The key, in the HUD provider's own keys, that `MODE_IN_COMBAT_KEY` copies.
const IN_COMBAT: &str = "in_combat";

/// The bus key that is true while `mod_id`'s switchable combat mode is
/// active.
pub fn mode_active_key(mod_id: &str) -> String {
    format!("core.mode.{}.active", mod_id.trim().to_ascii_lowercase())
}

/// Maximum UTF-8 byte length of a mod-authored text value.
pub const MAX_MOD_BUS_TEXT_BYTES: usize = 128;

/// Maximum UTF-8 byte length of a mod identifier (matches `record::MOST_MOD_ID_BYTES`).
pub const MAX_MOD_ID_BYTES: usize = 64;

/// One typed value stored in [`UiDataBus`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum BusValue {
    Bool(bool),
    Int(i64),
    Float(f32),
    Ratio(f32, f32),
    Text(String),
    Color([f32; 3]),
    /// A texture name for `bind_icon`. `None` clears the picture.
    Icon(Option<String>),
    /// A window position in logical pixels for `bind_pos`. A position that
    /// is not visible hides the control.
    Vec2 {
        x: f32,
        y: f32,
        visible: bool,
    },
}

/// What a player in the seat of a vehicle can read about it
/// ([`UiDataBus::populate_vehicle`]).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct VehicleValues<'a> {
    /// The name of the vehicle.
    pub name: &'a str,
    /// The name of the seat in the vehicle's record, such as `pilot`.
    pub seat: &'a str,
    /// Whether the player steers.
    pub steering: bool,
    pub speed_m_s: f32,
    pub top_speed_m_s: f32,
    /// From -1 (back) to 1 (ahead).
    pub throttle: f32,
    pub boost: bool,
    pub brake: bool,
    /// Whether the flight assist is on.
    pub assist: bool,
    /// What is left of the hull, and how much the whole hull is. A vehicle that
    /// cannot be damaged has none.
    pub hull: Option<(i32, i32)>,
    /// What is left of the shields at the front, the rear, the left and the right.
    /// A vehicle can have the first two, or all four, or none.
    pub shields: [Option<i32>; 4],
    /// How many points a whole shield has.
    pub shield_points: i32,
    /// What is left of the stamina of a creature that the player rides, from 0
    /// to 1. A vehicle has none.
    pub stamina: Option<f32>,
    /// How much of the lock of the seat's missiles is done, from 0 to 1. There is
    /// none without a target.
    pub lock: Option<f32>,
    /// The name of the craft that the missiles are locked on.
    pub target: Option<&'a str>,
    /// How far away that craft is, in metres.
    pub target_m: Option<f32>,
    /// The part of that craft that the missiles fly to. There is none when they fly to the whole
    /// craft.
    pub target_part: Option<&'a str>,
    /// Whether the jammer of an enemy keeps the missiles from getting locked.
    pub jammed: bool,
    /// How many missiles follow the vehicle.
    pub missiles: usize,
    /// How far away the nearest of these is, in metres.
    pub missile_m: Option<f32>,
    /// The 16 pips of the power as the engines, the shields, the weapons and the
    /// other systems have them. A vehicle without parts has none.
    pub power: Option<[u8; 4]>,
    /// The heat of the hottest part, from 0 to 1. A part stops at 1.
    pub heat: Option<f32>,
    /// Whether the part of the key for special parts can be used now. There is none
    /// without such a part.
    pub special_ready: Option<bool>,
    /// The same for the key for countermeasures.
    pub countermeasures_ready: Option<bool>,
    /// The parts of the vehicle, in the order of its hardpoints.
    pub parts: &'a [VehiclePart],
}

/// What a player can read about one part of the vehicle ([`VehicleValues::parts`]).
#[derive(Debug, Clone, PartialEq)]
pub struct VehiclePart {
    pub name: String,
    /// Whether it does its work now. A part that is broken, too hot, switched off or
    /// without power does not.
    pub works: bool,
    pub on: bool,
    /// How whole it is, from 0 to 1.
    pub hull: f32,
    /// From 0 to 1, where a part stops.
    pub heat: f32,
}

impl VehicleValues<'_> {
    /// The keys that are there only in a seat.
    const KEYS: [&'static str; 30] = [
        "core.vehicle.name",
        "core.vehicle.seat",
        "core.vehicle.steering",
        "core.vehicle.speed_m_s",
        "core.vehicle.speed_ratio",
        "core.vehicle.throttle",
        "core.vehicle.boost",
        "core.vehicle.brake",
        "core.vehicle.assist",
        "core.vehicle.hull",
        "core.vehicle.hull_ratio",
        "core.vehicle.stamina",
        "core.vehicle.lock",
        "core.vehicle.target",
        "core.vehicle.target_m",
        "core.vehicle.target_part",
        "core.vehicle.jammed",
        "core.vehicle.missiles",
        "core.vehicle.missile_m",
        Self::POWER[0],
        Self::POWER[1],
        Self::POWER[2],
        Self::POWER[3],
        "core.vehicle.heat",
        "core.vehicle.special_ready",
        "core.vehicle.countermeasures_ready",
        Self::SHIELDS[0],
        Self::SHIELDS[1],
        Self::SHIELDS[2],
        Self::SHIELDS[3],
    ];

    /// The keys of the shields, in the order of [`Self::shields`].
    const SHIELDS: [&'static str; 4] = [
        "core.vehicle.shield_front",
        "core.vehicle.shield_rear",
        "core.vehicle.shield_left",
        "core.vehicle.shield_right",
    ];

    /// The keys of the power, in the order of [`Self::power`].
    const POWER: [&'static str; 4] = [
        "core.vehicle.power_engines",
        "core.vehicle.power_shields",
        "core.vehicle.power_weapons",
        "core.vehicle.power_systems",
    ];

    /// The most pips that one channel of the power can have.
    const MOST_PIPS: f32 = 8.0;

    /// How many parts the vehicle has. The keys of each part have its number, from 0 on,
    /// and one of the names in [`Self::OF_PART`].
    const PART_COUNT: &'static str = "core.vehicle.part_count";

    const OF_PART: [&'static str; 6] = ["visible", "name", "works", "on", "hull", "heat"];
}

impl BusValue {
    /// Truthiness for `bind_visible`.
    pub fn as_bool(&self) -> bool {
        match self {
            BusValue::Bool(v) => *v,
            BusValue::Int(v) => *v != 0,
            BusValue::Float(v) => v.is_finite() && *v != 0.0,
            BusValue::Ratio(cur, max) => {
                cur.is_finite() && max.is_finite() && *cur > 0.0 && *max > 0.0
            }
            BusValue::Text(s) => !s.is_empty(),
            BusValue::Color(_) => true,
            BusValue::Icon(icon) => icon.is_some(),
            BusValue::Vec2 { visible, .. } => *visible,
        }
    }

    /// Normalised `[0.0, 1.0]` share for `bind_progress`.
    pub fn as_ratio(&self) -> Option<f32> {
        match self {
            BusValue::Ratio(cur, max) => {
                if !cur.is_finite() || !max.is_finite() || *max <= 0.0 {
                    Some(0.0)
                } else {
                    Some((*cur / *max).clamp(0.0, 1.0))
                }
            }
            BusValue::Float(v) => {
                if v.is_finite() {
                    Some(v.clamp(0.0, 1.0))
                } else {
                    Some(0.0)
                }
            }
            BusValue::Int(v) => Some((*v as f32).clamp(0.0, 1.0)),
            BusValue::Bool(v) => Some(if *v { 1.0 } else { 0.0 }),
            _ => None,
        }
    }

    /// Formatted string for `bind_text`.
    pub fn as_text(&self) -> String {
        match self {
            BusValue::Text(s) => s.clone(),
            BusValue::Int(v) => v.to_string(),
            BusValue::Float(v) => format!("{v:.1}"),
            BusValue::Ratio(cur, max) => format!("{cur:.0}/{max:.0}"),
            BusValue::Bool(v) => {
                if *v {
                    "true".to_string()
                } else {
                    "false".to_string()
                }
            }
            BusValue::Color([r, g, b]) => format!(
                "#{:02x}{:02x}{:02x}",
                (r.clamp(0.0, 1.0) * 255.0).round() as u8,
                (g.clamp(0.0, 1.0) * 255.0).round() as u8,
                (b.clamp(0.0, 1.0) * 255.0).round() as u8,
            ),
            BusValue::Icon(icon) => icon.clone().unwrap_or_else(String::new),
            BusValue::Vec2 { x, y, .. } => format!("{x:.0},{y:.0}"),
        }
    }

    /// RGB colour triple for `bind_color`.
    pub fn as_color(&self) -> Option<[f32; 3]> {
        match self {
            BusValue::Color(rgb) => Some(*rgb),
            _ => None,
        }
    }

    /// The texture name for `bind_icon`. An empty name clears the picture.
    /// A text value counts as a texture name too.
    pub fn as_icon(&self) -> Option<String> {
        match self {
            BusValue::Icon(icon) => Some(icon.clone().unwrap_or_else(String::new)),
            BusValue::Text(name) => Some(name.clone()),
            _ => None,
        }
    }

    /// The window position and whether it shows, for `bind_pos`.
    pub fn as_pos(&self) -> Option<([f32; 2], bool)> {
        match self {
            BusValue::Vec2 { x, y, visible } => Some(([*x, *y], *visible)),
            _ => None,
        }
    }

    /// The width and height in layout pixels, for `bind_size`. A single
    /// number sets both. A size that is not a positive finite number is
    /// ignored.
    pub fn as_size(&self) -> Option<[f32; 2]> {
        let size = match self {
            BusValue::Float(side) => [*side; 2],
            BusValue::Int(side) => [*side as f32; 2],
            BusValue::Vec2 { x, y, .. } => [*x, *y],
            _ => return None,
        };
        size.iter()
            .all(|n| n.is_finite() && *n > 0.0)
            .then_some(size)
    }
}

/// Key-value bus attached to [`crate::vm::ViewModel`].
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UiDataBus {
    values: BTreeMap<String, BusValue>,
    #[serde(skip)]
    revision: u64,
}

impl UiDataBus {
    /// True when no keys are stored (used by `serde(skip_serializing_if)` so
    /// existing captures serialize identically).
    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }

    /// Monotonic revision bumped only when a key's value actually changes.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Reads a key from the bus. Mod-scoped keys (`mod:<mod_id>:<key>`)
    /// match the mod identifier case-insensitively.
    pub fn get(&self, key: &str) -> Option<&BusValue> {
        if let Some(val) = self.values.get(key) {
            return Some(val);
        }
        let rest = key.strip_prefix("mod:")?;
        let (mod_id, local) = rest.split_once(':')?;
        if !mod_id.bytes().any(|b| b.is_ascii_uppercase()) {
            return None;
        }
        let normalized = format!("mod:{}:{local}", mod_id.to_ascii_lowercase());
        self.values.get(&normalized)
    }

    /// All stored key-value pairs.
    pub fn values(&self) -> &BTreeMap<String, BusValue> {
        &self.values
    }

    fn set_core_ref(&mut self, key: &str, value: BusValue) {
        if self.values.get(key) != Some(&value) {
            self.values.insert(key.to_string(), value);
            self.revision = self.revision.wrapping_add(1);
        }
    }

    fn set_core_str(&mut self, key: &str, value: &str) {
        if let Some(BusValue::Text(existing)) = self.values.get(key)
            && existing == value
        {
            return;
        }
        self.values
            .insert(key.to_string(), BusValue::Text(value.to_string()));
        self.revision = self.revision.wrapping_add(1);
    }

    fn set_internal(&mut self, key: String, value: BusValue) {
        if self.values.get(&key) != Some(&value) {
            self.values.insert(key, value);
            self.revision = self.revision.wrapping_add(1);
        }
    }

    fn remove_internal(&mut self, key: &str) {
        if self.values.remove(key).is_some() {
            self.revision = self.revision.wrapping_add(1);
        }
    }

    /// Sets a read-only core key (`core.<name>`). Zero-allocation when the
    /// key already exists with the same value.
    pub fn set_core(&mut self, key: &str, value: BusValue) {
        if key.starts_with("core.") {
            self.set_core_ref(key, value);
        } else {
            let full = format!("core.{key}");
            self.set_internal(full, value);
        }
    }

    /// Populates the standard `core.*` HUD keys from the current view model state.
    pub fn populate_core(
        &mut self,
        hud: Option<&HudView>,
        target: Option<&TargetView>,
        combat: bool,
        paused: bool,
    ) {
        if let Some(hud) = hud {
            self.set_core("core.hp", BusValue::Int(i64::from(hud.hp.0)));
            self.set_core("core.max_hp", BusValue::Int(i64::from(hud.hp.1)));
            self.set_core("core.fp", BusValue::Int(i64::from(hud.fp.0)));
            self.set_core("core.max_fp", BusValue::Int(i64::from(hud.fp.1)));
            self.set_core(
                "core.hp_ratio",
                BusValue::Ratio(hud.hp.0 as f32, hud.hp.1.max(1) as f32),
            );
            self.set_core(
                "core.fp_ratio",
                BusValue::Ratio(hud.fp.0 as f32, hud.fp.1.max(1) as f32),
            );
        } else {
            for key in [
                "core.hp",
                "core.max_hp",
                "core.fp",
                "core.max_fp",
                "core.hp_ratio",
                "core.fp_ratio",
            ] {
                self.remove_internal(key);
            }
        }

        if let Some(target) = target {
            let name = String::from_utf8_lossy(&target.name).into_owned();
            self.set_core("core.target.name", BusValue::Text(name));
            if let Some((cur, max)) = target.hp {
                self.set_core(
                    "core.target.hp_ratio",
                    BusValue::Ratio(cur as f32, max.max(1) as f32),
                );
            } else {
                self.remove_internal("core.target.hp_ratio");
            }
        } else {
            self.remove_internal("core.target.name");
            self.remove_internal("core.target.hp_ratio");
        }

        self.set_core("core.combat", BusValue::Bool(combat));
        self.set_core("core.paused", BusValue::Bool(paused));
    }

    /// Populates `core.saber.*` keys from the local player's active saber state.
    pub fn populate_saber(&mut self, style: Option<(u8, &str, [f32; 3])>, lit: bool) {
        self.set_core_ref("core.saber.lit", BusValue::Bool(lit));
        if let Some((code, name, [r, g, b])) = style {
            self.set_core_ref("core.saber.style", BusValue::Int(i64::from(code)));
            self.set_core_str("core.saber.style_name", name);
            self.set_core_ref("core.saber.style_color", BusValue::Color([r, g, b]));
        } else {
            self.set_core_ref("core.saber.style", BusValue::Int(0));
            self.set_core_str("core.saber.style_name", "");
            self.remove_internal("core.saber.style_color");
        }
    }

    /// Populates the `core.vehicle.*` keys from the vehicle that the player sits
    /// in. On foot only `core.vehicle.seated` is there, and it is false.
    pub fn populate_vehicle(&mut self, vehicle: Option<&VehicleValues>) {
        self.set_core_ref("core.vehicle.seated", BusValue::Bool(vehicle.is_some()));
        let Some(now) = vehicle else {
            if self.values.contains_key("core.vehicle.name") {
                for key in VehicleValues::KEYS {
                    self.remove_internal(key);
                }
                self.populate_vehicle_parts(&[]);
                self.remove_internal(VehicleValues::PART_COUNT);
            }
            return;
        };
        self.populate_vehicle_parts(now.parts);
        self.set_core_str("core.vehicle.name", now.name);
        self.set_core_str("core.vehicle.seat", now.seat);
        self.set_core_ref("core.vehicle.steering", BusValue::Bool(now.steering));
        self.set_core_ref("core.vehicle.speed_m_s", BusValue::Float(now.speed_m_s));
        self.set_core_ref(
            "core.vehicle.speed_ratio",
            BusValue::Ratio(now.speed_m_s, now.top_speed_m_s.max(0.1)),
        );
        self.set_core_ref("core.vehicle.throttle", BusValue::Float(now.throttle));
        self.set_core_ref("core.vehicle.boost", BusValue::Bool(now.boost));
        self.set_core_ref("core.vehicle.brake", BusValue::Bool(now.brake));
        self.set_core_ref("core.vehicle.assist", BusValue::Bool(now.assist));
        if let Some((hull, whole)) = now.hull {
            self.set_core_ref("core.vehicle.hull", BusValue::Int(i64::from(hull)));
            self.set_core_ref(
                "core.vehicle.hull_ratio",
                BusValue::Ratio(hull as f32, whole.max(1) as f32),
            );
        } else {
            self.remove_internal("core.vehicle.hull");
            self.remove_internal("core.vehicle.hull_ratio");
        }
        for (key, points) in VehicleValues::SHIELDS.into_iter().zip(now.shields) {
            match points {
                Some(points) => {
                    let whole = now.shield_points.max(1) as f32;
                    self.set_core_ref(key, BusValue::Ratio(points as f32, whole));
                }
                None => self.remove_internal(key),
            }
        }
        if let Some(stamina) = now.stamina {
            self.set_core_ref("core.vehicle.stamina", BusValue::Ratio(stamina, 1.0));
        } else {
            self.remove_internal("core.vehicle.stamina");
        }
        if let Some(lock) = now.lock {
            self.set_core_ref("core.vehicle.lock", BusValue::Ratio(lock, 1.0));
        } else {
            self.remove_internal("core.vehicle.lock");
        }
        if let Some(target) = now.target {
            self.set_core_str("core.vehicle.target", target);
        } else {
            self.remove_internal("core.vehicle.target");
        }
        if let Some(part) = now.target_part {
            self.set_core_str("core.vehicle.target_part", part);
        } else {
            self.remove_internal("core.vehicle.target_part");
        }
        self.set_core_ref("core.vehicle.jammed", BusValue::Bool(now.jammed));
        let missiles = i64::try_from(now.missiles).unwrap_or(i64::MAX);
        self.set_core_ref("core.vehicle.missiles", BusValue::Int(missiles));
        for (key, metres) in [
            ("core.vehicle.target_m", now.target_m),
            ("core.vehicle.missile_m", now.missile_m),
        ] {
            match metres {
                Some(metres) => self.set_core_ref(key, BusValue::Float(metres)),
                None => self.remove_internal(key),
            }
        }
        for (nth, key) in VehicleValues::POWER.into_iter().enumerate() {
            match now.power {
                Some(pips) => {
                    let share = BusValue::Ratio(f32::from(pips[nth]), VehicleValues::MOST_PIPS);
                    self.set_core_ref(key, share);
                }
                None => self.remove_internal(key),
            }
        }
        match now.heat {
            Some(heat) => self.set_core_ref("core.vehicle.heat", BusValue::Ratio(heat, 1.0)),
            None => self.remove_internal("core.vehicle.heat"),
        }
        for (key, is_ready) in [
            ("core.vehicle.special_ready", now.special_ready),
            (
                "core.vehicle.countermeasures_ready",
                now.countermeasures_ready,
            ),
        ] {
            match is_ready {
                Some(is_ready) => self.set_core_ref(key, BusValue::Bool(is_ready)),
                None => self.remove_internal(key),
            }
        }
    }

    /// Writes the keys of the parts of the vehicle, and takes away those of parts that are
    /// no longer there.
    fn populate_vehicle_parts(&mut self, parts: &[VehiclePart]) {
        use std::fmt::Write as _;

        let before = match self.values.get(VehicleValues::PART_COUNT) {
            Some(BusValue::Int(count)) => usize::try_from(*count).unwrap_or(0),
            _ => 0,
        };
        let count = i64::try_from(parts.len()).unwrap_or(i64::MAX);
        self.set_core_ref(VehicleValues::PART_COUNT, BusValue::Int(count));
        let mut key = String::with_capacity(32);
        for nth in 0..before.max(parts.len()) {
            for suffix in VehicleValues::OF_PART {
                key.clear();
                let _ = write!(key, "core.vehicle.part.{nth}.{suffix}");
                let Some(part) = parts.get(nth) else {
                    self.remove_internal(&key);
                    continue;
                };
                match suffix {
                    "name" => self.set_core_str(&key, &part.name),
                    "works" => self.set_core_ref(&key, BusValue::Bool(part.works)),
                    "on" => self.set_core_ref(&key, BusValue::Bool(part.on)),
                    "hull" => self.set_core_ref(&key, BusValue::Ratio(part.hull, 1.0)),
                    "heat" => self.set_core_ref(&key, BusValue::Ratio(part.heat, 1.0)),
                    _ => self.set_core_ref(&key, BusValue::Bool(true)),
                }
            }
        }
    }

    /// Populates `core.dialog.*` keys from the active conversation view using
    /// the default page size ([`DEFAULT_DIALOG_PAGE_SIZE`]).
    pub fn populate_dialog(&mut self, dialog: Option<&crate::vm::DialogView>) {
        self.populate_dialog_with_page_size(dialog, DEFAULT_DIALOG_PAGE_SIZE);
    }

    /// Populates `core.dialog.*` keys from the active conversation view,
    /// exposing up to [`MAX_DIALOG_REPLIES`] (30) replies plus speaker, tags,
    /// focus, `page_size`, co-op peer marks, host-only flags, and leave
    /// availability.
    ///
    /// Zero-allocation on steady frames outside dialogue; removes stale
    /// `core.dialog.reply.*` entries when dialogue ends or the reply count
    /// shrinks.
    pub fn populate_dialog_with_page_size(
        &mut self,
        dialog: Option<&crate::vm::DialogView>,
        page_size: usize,
    ) {
        use std::fmt::Write as _;

        let page_size = page_size.clamp(1, MAX_DIALOG_REPLIES);
        let was_active = self.values.get("core.dialog.active") == Some(&BusValue::Bool(true));
        let prev_count = match self.values.get("core.dialog.reply_count") {
            Some(BusValue::Int(n)) if *n > 0 => (*n as usize).min(MAX_DIALOG_REPLIES),
            _ => 0,
        };
        let Some(dlg) = dialog else {
            if !was_active && prev_count == 0 {
                return;
            }
            self.set_core_ref("core.dialog.active", BusValue::Bool(false));
            self.set_core_ref("core.dialog.answering", BusValue::Bool(false));
            self.set_core_ref("core.dialog.reply_count", BusValue::Int(0));
            self.set_core_ref("core.dialog.focus", BusValue::Int(0));
            self.set_core_ref("core.dialog.page", BusValue::Int(0));
            self.set_core_ref("core.dialog.page_size", BusValue::Int(page_size as i64));
            self.set_core_ref("core.dialog.can_leave", BusValue::Bool(false));
            self.set_core_ref("core.dialog.leave_locked", BusValue::Bool(false));
            self.set_core_str("core.dialog.line", "");
            self.set_core_str("core.dialog.speaker", "");
            self.set_core_str("core.dialog.leave_key", "");
            let mut key = String::with_capacity(36);
            for i in 0..prev_count {
                for suffix in [
                    "visible",
                    "text",
                    "raw",
                    "tag",
                    "host_only",
                    "marks",
                    "focused",
                ] {
                    key.clear();
                    let _ = write!(key, "core.dialog.reply.{i}.{suffix}");
                    self.remove_internal(&key);
                }
            }
            return;
        };

        let count = dlg.replies.len().min(MAX_DIALOG_REPLIES);
        let line_str = fmt_odyssey::code_page(&dlg.said);
        let speaker_str = dlg.speaker.as_deref().unwrap_or("");
        let leave_key_str = fmt_odyssey::code_page(&dlg.leave_key);

        self.set_core_ref("core.dialog.active", BusValue::Bool(true));
        self.set_core_str("core.dialog.line", &line_str);
        self.set_core_str("core.dialog.speaker", speaker_str);
        self.set_core_ref("core.dialog.answering", BusValue::Bool(count > 0));
        self.set_core_ref("core.dialog.reply_count", BusValue::Int(count as i64));
        self.set_core_ref("core.dialog.focus", BusValue::Int(i64::from(dlg.focus)));
        self.set_core_ref(
            "core.dialog.page",
            BusValue::Int((usize::from(dlg.focus) / page_size) as i64),
        );
        self.set_core_ref("core.dialog.page_size", BusValue::Int(page_size as i64));
        self.set_core_ref("core.dialog.can_leave", BusValue::Bool(dlg.leave.is_some()));
        self.set_core_ref(
            "core.dialog.leave_locked",
            BusValue::Bool(dlg.leave == Some(false)),
        );
        self.set_core_str("core.dialog.leave_key", &leave_key_str);

        let mut key = String::with_capacity(36);
        for i in 0..count {
            let raw = fmt_odyssey::code_page(&dlg.replies[i]);
            let (tag, body) = match (dlg.reply_tags.get(i), dlg.reply_bodies.get(i)) {
                (Some(t), Some(b)) => (t.as_deref().unwrap_or(""), b.as_str()),
                _ => ("", ""),
            };
            let parsed_fallback =
                if dlg.reply_tags.get(i).is_some() && dlg.reply_bodies.get(i).is_some() {
                    None
                } else {
                    let stripped = strip_reply_number(&raw);
                    let (t, b) = crate::vm::parse_reply_tag(stripped);
                    Some((t.unwrap_or_else(String::new), b))
                };
            let (tag, body) = match &parsed_fallback {
                Some((t, b)) => (t.as_str(), b.as_str()),
                None => (tag, body),
            };
            let host_only = dlg.host_only.get(i).copied().unwrap_or(false);
            let mark = dlg
                .marks
                .as_ref()
                .and_then(|ms| ms.iter().find(|(nth, _)| usize::from(*nth) == i))
                .map(|(_, bytes)| fmt_odyssey::code_page(bytes));
            let mark_str = mark.as_deref().unwrap_or("");

            key.clear();
            let _ = write!(key, "core.dialog.reply.{i}.visible");
            self.set_core_ref(&key, BusValue::Bool(true));

            key.clear();
            let _ = write!(key, "core.dialog.reply.{i}.text");
            self.set_core_str(&key, body);

            key.clear();
            let _ = write!(key, "core.dialog.reply.{i}.raw");
            self.set_core_str(&key, &raw);

            key.clear();
            let _ = write!(key, "core.dialog.reply.{i}.tag");
            self.set_core_str(&key, tag);

            key.clear();
            let _ = write!(key, "core.dialog.reply.{i}.host_only");
            self.set_core_ref(&key, BusValue::Bool(host_only));

            key.clear();
            let _ = write!(key, "core.dialog.reply.{i}.marks");
            self.set_core_str(&key, mark_str);

            key.clear();
            let _ = write!(key, "core.dialog.reply.{i}.focused");
            self.set_core_ref(&key, BusValue::Bool(usize::from(dlg.focus) == i));
        }

        for i in count..prev_count {
            for suffix in [
                "visible",
                "text",
                "raw",
                "tag",
                "host_only",
                "marks",
                "focused",
            ] {
                key.clear();
                let _ = write!(key, "core.dialog.reply.{i}.{suffix}");
                self.remove_internal(&key);
            }
        }
    }

    /// Publishes which switchable combat modes are active.
    /// `core.mode.active` is true while any mode is active, and
    /// `core.mode.<mod_id>.active` is true for each mod in `active`. Each
    /// mod in `known` that is not active gets false.
    pub fn populate_modes<'a>(
        &mut self,
        known: impl IntoIterator<Item = &'a str>,
        active: impl IntoIterator<Item = &'a str> + Clone,
    ) {
        let mut any = false;
        for mod_id in active.clone() {
            any = true;
            self.set_internal(mode_active_key(mod_id), BusValue::Bool(true));
        }
        for mod_id in known {
            if !active.clone().into_iter().any(|on| on == mod_id) {
                self.set_internal(mode_active_key(mod_id), BusValue::Bool(false));
            }
        }
        self.set_core_ref(MODE_ACTIVE_KEY, BusValue::Bool(any));
    }

    /// Publishes which parts of the client the active modes provide.
    /// `core.mode.kotor_hud` is true while `hud_mod`, the mod whose mode
    /// provides KOTOR's HUD, is known, and `core.mode.hud_mod` names it.
    /// `core.mode.kotor_controls` is `kotor_controls`. `core.mode.in_combat`
    /// then copies the HUD provider's own `in_combat` key.
    pub fn populate_mode_parts(&mut self, hud_mod: Option<&str>, kotor_controls: bool) {
        let hud_mod = hud_mod.and_then(normalize_mod_id);
        self.set_core_ref(MODE_KOTOR_HUD_KEY, BusValue::Bool(hud_mod.is_some()));
        self.set_core_ref(MODE_KOTOR_CONTROLS_KEY, BusValue::Bool(kotor_controls));
        match &hud_mod {
            Some(mod_id) => self.set_core_str(MODE_HUD_MOD_KEY, mod_id),
            None => self.remove_internal(MODE_HUD_MOD_KEY),
        }
        self.copy_in_combat();
    }

    /// The mod whose mode provides KOTOR's HUD (`MODE_HUD_MOD_KEY`).
    pub fn hud_mod(&self) -> Option<String> {
        match self.values.get(MODE_HUD_MOD_KEY) {
            Some(BusValue::Text(mod_id)) => Some(mod_id.clone()),
            _ => None,
        }
    }

    /// The HUD provider's own key `key` (`mod:<hud_mod>:<key>`). None while
    /// no active mode provides KOTOR's HUD.
    pub fn hud_mod_value(&self, key: &str) -> Option<&BusValue> {
        let mod_id = self.hud_mod()?;
        self.values.get(&format!("mod:{mod_id}:{key}"))
    }

    /// Sets `MODE_IN_COMBAT_KEY` to the HUD provider's `in_combat` key, or
    /// removes it while there is none.
    fn copy_in_combat(&mut self) {
        match self.hud_mod_value(IN_COMBAT).cloned() {
            Some(value) => self.set_core_ref(MODE_IN_COMBAT_KEY, value),
            None => self.remove_internal(MODE_IN_COMBAT_KEY),
        }
    }

    /// Whether the control's `when_mode_active` condition holds. A control
    /// without the field always passes. An empty name means any mode.
    pub fn mode_condition(&self, control: &Control) -> bool {
        match control.own.when_mode_active.as_deref() {
            None => true,
            Some("") => self.get(MODE_ACTIVE_KEY).is_some_and(BusValue::as_bool),
            Some(mod_id) => self
                .get(&mode_active_key(mod_id))
                .is_some_and(BusValue::as_bool),
        }
    }

    /// Sets a mod-namespaced key under `"mod:<mod_id>:<key>"`.
    ///
    /// Enforces namespace isolation, lowercased mod ID matching, the 256-key
    /// per-mod cap, and the 128-byte text length cap. Returns `false` if
    /// the mod ID or key is invalid or the mod has already reached
    /// [`MAX_MOD_BUS_KEYS`] distinct keys.
    pub fn set_mod(&mut self, mod_id: &str, key: &str, value: BusValue) -> bool {
        let Some(mod_id) = normalize_mod_id(mod_id) else {
            return false;
        };
        if !valid_key(key) {
            return false;
        }
        let prefix = format!("mod:{mod_id}:");
        let full = format!("{prefix}{key}");
        if !self.values.contains_key(&full) {
            let existing = self
                .values
                .keys()
                .filter(|k| k.starts_with(&prefix))
                .count();
            if existing >= MAX_MOD_BUS_KEYS {
                return false;
            }
        }
        let clamped = clamp_value(value);
        self.set_internal(full, clamped);
        if key == IN_COMBAT {
            self.copy_in_combat();
        }
        true
    }

    /// Removes one mod-namespaced key.
    pub fn remove_mod(&mut self, mod_id: &str, key: &str) {
        let Some(mod_id) = normalize_mod_id(mod_id) else {
            return;
        };
        if !valid_key(key) {
            return;
        }
        let full = format!("mod:{mod_id}:{key}");
        self.remove_internal(&full);
        if key == IN_COMBAT {
            self.copy_in_combat();
        }
    }

    /// Clears every key owned by `mod_id` (e.g. on profile change or disable).
    pub fn clear_mod(&mut self, mod_id: &str) {
        let Some(mod_id) = normalize_mod_id(mod_id) else {
            return;
        };
        let prefix = format!("mod:{mod_id}:");
        let before = self.values.len();
        self.values.retain(|k, _| !k.starts_with(&prefix));
        if self.values.len() != before {
            self.revision = self.revision.wrapping_add(1);
        }
        self.copy_in_combat();
    }

    /// Clears all `mod:*` keys while preserving `core.*` keys.
    pub fn clear_all_mods(&mut self) {
        let before = self.values.len();
        self.values.retain(|k, _| !k.starts_with("mod:"));
        if self.values.len() != before {
            self.revision = self.revision.wrapping_add(1);
        }
        self.copy_in_combat();
    }

    /// Applies any declarative `bind_*` fields from `control.own` onto `state`.
    pub fn apply_bindings(&self, control: &Control, state: &mut ControlState) {
        if !self.mode_condition(control) {
            if !control.own.patched_existing {
                state.hidden = true;
            }
            return;
        }
        let own = &control.own;
        if let Some(key) = own.bind_visible.as_deref() {
            let (negated, lookup) = match key.strip_prefix('!') {
                Some(rest) => (true, rest),
                None => (false, key),
            };
            let visible = self.get(lookup).is_some_and(BusValue::as_bool);
            let show = if negated { !visible } else { visible };
            if !show {
                state.hidden = true;
            }
        }
        if let Some(key) = own.bind_text.as_deref()
            && let Some(val) = self.get(key)
        {
            state.text = Some(crate::strings::bytes(&val.as_text()));
            state.strref = None;
        }
        if let Some(key) = own.bind_strref.as_deref()
            && let Some(strref) = self
                .get(key)
                .and_then(|val| val.as_text().trim().parse().ok())
            && strref > 0
        {
            state.text = None;
            state.strref = Some(strref);
            // The game's messages name the pause key with a token. Space
            // pauses the game here, as it does in KOTOR on PC.
            if !state.tokens.iter().any(|(token, _)| *token == "Pause") {
                state.tokens.push(("Pause", b"Space".to_vec()));
            }
        }
        if let Some(key) = own.bind_progress.as_deref()
            && let Some(val) = self.get(key)
            && let Some(ratio) = val.as_ratio()
        {
            state.value = Some(ratio);
        }
        if let Some(key) = own.bind_color.as_deref()
            && let Some(val) = self.get(key)
            && let Some(rgb) = val.as_color()
        {
            state.tint = Some(rgb);
            if control.kind == Kind::Progress {
                state.bar.1 = Some(rgb);
            }
        }
        if let Some(key) = own.bind_icon.as_deref()
            && let Some(icon) = self.get(key).and_then(BusValue::as_icon)
        {
            state.fill = Some(icon);
        }
        state.spin = own.spin;
        if let Some(key) = own.bind_pos.as_deref()
            && let Some((_, visible)) = self.get(key).and_then(BusValue::as_pos)
            && !visible
        {
            state.hidden = true;
        }
    }

    /// A copy of `gui` with each `bind_size` control resized around its
    /// middle, and each `bind_pos` control moved so that its middle stands
    /// at its bus position. `to_frame` turns a window position into the
    /// layout's frame pixels. Each moved control stays inside the frame.
    /// A control with `bind_edge` is placed by KOTOR 1's rule instead
    /// (`edge_placed`). Returns `None` when no control has a size or a
    /// position on the bus.
    pub fn positioned(&self, gui: &Gui, to_frame: impl Fn([f32; 2]) -> [f32; 2]) -> Option<Gui> {
        if !gui.controls.iter().any(control_has_pos) {
            return None;
        }
        let (frame_w, frame_h) = gui.frame();
        let area = crate::screens::hud::arrow_area(gui);
        let mut moved = false;
        let mut hidden = Vec::new();
        let mut out = gui.clone();
        let mut stack: Vec<&mut Control> = out.controls.iter_mut().collect();
        while let Some(control) = stack.pop() {
            if let Some(key) = control.own.bind_size.as_deref()
                && let Some([width, height]) = self.get(key).and_then(BusValue::as_size)
            {
                let extent = &mut control.extent;
                let (width, height) = (width.round() as i32, height.round() as i32);
                extent.left += (extent.width - width) / 2;
                extent.top += (extent.height - height) / 2;
                extent.width = width;
                extent.height = height;
                moved = true;
            }
            if let Some(key) = control.own.bind_pos.as_deref()
                && let Some((at, _)) = self.get(key).and_then(BusValue::as_pos)
                && control.own.bind_edge.is_some()
            {
                let origin = [gui.extent.left, gui.extent.top];
                if !self.edge_placed(control, to_frame(at), area, (origin, (frame_w, frame_h))) {
                    hidden.push(control.tag.clone());
                }
                moved = true;
            } else if let Some(key) = control.own.bind_pos.as_deref()
                && let Some((at, _)) = self.get(key).and_then(BusValue::as_pos)
            {
                let [x, y] = to_frame(at);
                let extent = &mut control.extent;
                let left = (x - extent.width as f32 / 2.0)
                    .clamp(0.0, (frame_w - extent.width).max(0) as f32);
                let top = (y - extent.height as f32 / 2.0)
                    .clamp(0.0, (frame_h - extent.height).max(0) as f32);
                extent.left = left.round() as i32 - gui.extent.left;
                extent.top = top.round() as i32 - gui.extent.top;
                moved = true;
            }
            stack.extend(control.children.iter_mut());
        }
        if !hidden.is_empty() {
            drop_tagged(&mut out.controls, &hidden);
        }
        moved.then_some(out)
    }

    /// Places `control`, which has `bind_edge`, by KOTOR 1's rule
    /// (`hud::indicator`). Its reticle point is `point`, in frame pixels,
    /// and `area` is the HUD's arrow area. `origin` is the gui's own left
    /// and top, and `frame` is the frame's size. An arrow takes the texture of
    /// the `bind_edge` key and its turn. Returns false when the control
    /// should hide, which is when it needs an arrow but the key has no
    /// texture.
    fn edge_placed(
        &self,
        control: &mut Control,
        point: [f32; 2],
        area: Rect,
        ([left, top], frame): ([i32; 2], (i32, i32)),
    ) -> bool {
        use crate::screens::hud::{ARROW_SIZE, Indicator, indicator};
        let behind = (control.own.bind_behind.as_deref())
            .and_then(|key| self.get(key))
            .is_some_and(BusValue::as_bool);
        let edge = control.own.bind_edge.clone();
        let arrow = (edge.as_deref())
            .and_then(|key| self.get(key))
            .and_then(BusValue::as_icon)
            .is_some_and(|icon| !icon.is_empty());
        let extent = &mut control.extent;
        match indicator(point, behind, area, frame, extent.width) {
            Indicator::Reticle { left: x, top: y } => {
                extent.left = x - left;
                extent.top = y - top;
                true
            }
            Indicator::Arrow {
                left: x,
                top: y,
                to,
            } if arrow => {
                *extent = Rect {
                    left: x - left,
                    top: y - top,
                    width: ARROW_SIZE,
                    height: ARROW_SIZE,
                };
                control.own.bind_icon = edge;
                control.own.spin = to.spin();
                true
            }
            Indicator::Arrow { .. } => false,
        }
    }
}

/// `controls` and their children without those tagged with one of `tags`.
fn drop_tagged(controls: &mut Vec<Control>, tags: &[String]) {
    controls.retain(|control| !tags.contains(&control.tag));
    for control in controls {
        drop_tagged(&mut control.children, tags);
    }
}

fn control_has_pos(control: &Control) -> bool {
    control.own.bind_pos.is_some()
        || control.own.bind_size.is_some()
        || control.children.iter().any(control_has_pos)
}

/// True when `control` (or any descendant) uses at least one declarative `bind_*` field.
pub fn control_has_bindings(control: &Control) -> bool {
    let own = &control.own;
    if own.bind_text.is_some()
        || own.bind_strref.is_some()
        || own.bind_progress.is_some()
        || own.bind_visible.is_some()
        || own.bind_color.is_some()
        || own.bind_icon.is_some()
        || own.bind_pos.is_some()
        || own.bind_size.is_some()
        || own.when_mode_active.is_some()
    {
        return true;
    }
    control.children.iter().any(control_has_bindings)
}

/// True when any control in `gui` uses a declarative `bind_*` field.
pub fn gui_has_bindings(gui: &Gui) -> bool {
    gui.controls.iter().any(control_has_bindings)
}

/// Validates and lowercases a mod identifier using the same rule as
/// `record::validate_mod_id`: non-empty, at most [`MAX_MOD_ID_BYTES`] bytes,
/// ASCII `[a-z0-9._-]`, and not starting or ending with `.` or `-`.
pub fn normalize_mod_id(raw: &str) -> Option<String> {
    let id = raw.trim().to_ascii_lowercase();
    if id.is_empty() || id.len() > MAX_MOD_ID_BYTES {
        return None;
    }
    if id.starts_with('.') || id.ends_with('.') || id.starts_with('-') || id.ends_with('-') {
        return None;
    }
    if !id
        .bytes()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'_' | b'-'))
    {
        return None;
    }
    Some(id)
}

/// True when `raw` is accepted by [`normalize_mod_id`].
pub fn is_valid_mod_id(raw: &str) -> bool {
    normalize_mod_id(raw).is_some()
}

/// Maximum number of dialogue replies published on `core.dialog.reply.<i>.*`
/// (matching `sim::script::dialogue::REPLIES_MAX = 30`).
pub const MAX_DIALOG_REPLIES: usize = 30;

/// Stock fallback page size for dialogue pagination when the active layout
/// does not declare a custom slot count.
pub const DEFAULT_DIALOG_PAGE_SIZE: usize = 6;

/// Typed built-in `@dialog:*` action.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DialogAction {
    Reply(u8),
    Skip,
    Leave,
    PageNext,
    PagePrev,
}

/// Typed `on_press` / `Component::hit_test` UI action shared across `OverPlay`
/// surfaces and declarative components.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UiAction {
    Dialog(DialogAction),
    ModInput {
        mod_id: String,
        input_id: String,
    },
    /// A `view:<input_id>:<arg>` event for the view mods (UI Data Bus v2).
    View {
        input_id: String,
        arg: i32,
    },
    /// A built-in `@hud:*` action (UI Data Bus v2).
    Hud(HudAction),
}

/// Typed built-in `@hud:*` action.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HudAction {
    /// Pause or unpause the game (`@hud:pause`).
    Pause,
    /// Solo mode on or off (`@hud:solo`).
    Solo,
    /// Stealth mode on or off (`@hud:stealth`).
    Stealth,
    /// The party member in the portrait slot leads (`@hud:lead:0` to `@hud:lead:2`).
    Lead(u8),
    /// Open a menu screen by name (`@hud:open:inventory`).
    Open(String),
    /// Open the area map (`@hud:minimap`).
    Minimap,
    /// Swap the weapon sets (`@hud:swap_weapons`).
    SwapWeapons,
}

/// The kinds of pointer event a HUD control can answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UiEventKind {
    Click,
    RightClick,
    WheelUp,
    WheelDown,
}

impl UiEventKind {
    /// The control's event spec for this kind.
    pub fn spec(self, own: &fmt_odyssey::gui::Own) -> Option<&str> {
        match self {
            UiEventKind::Click => own.on_press.as_deref(),
            UiEventKind::RightClick => own.on_right_click.as_deref(),
            UiEventKind::WheelUp => own.on_wheel_up.as_deref(),
            UiEventKind::WheelDown => own.on_wheel_down.as_deref(),
        }
    }
}

/// The most party portrait slots `@hud:lead:<slot>` names.
pub const HUD_LEAD_SLOTS: u8 = 3;

/// Parses a `view:<input_id>:<arg>` event spec. The input id follows the mod
/// id rule and the argument is a 32-bit signed integer.
pub fn parse_view_event(spec: &str) -> Option<(String, i32)> {
    let rest = spec.trim().strip_prefix("view:")?;
    let (input_id, arg) = rest.rsplit_once(':')?;
    let input_id = normalize_mod_id(input_id)?;
    if input_id.len() > MAX_VIEW_EVENT_ID_BYTES {
        return None;
    }
    Some((input_id, arg.trim().parse().ok()?))
}

/// The longest input id a `view:` event may name (`mod_abi::view::MAX_UI_EVENT_ID_BYTES`).
pub const MAX_VIEW_EVENT_ID_BYTES: usize = 32;

/// Checks an event spec from a layout file and writes it in its canonical
/// form: a built-in `@dialog:*` or `@hud:*` action, a `view:<input_id>:<arg>`
/// event, or a `<sim_mod_id>:<input_id>` mod input.
pub fn canonical_event(spec: &str) -> Option<String> {
    if let Some(builtin) = parse_builtin_action(spec) {
        return Some(builtin);
    }
    if let Some((input_id, arg)) = parse_view_event(spec) {
        return Some(format!("view:{input_id}:{arg}"));
    }
    let (mod_id, input_id) = parse_mod_input(spec)?;
    Some(format!("{mod_id}:{input_id}"))
}

/// Parses an `on_press` or component hit-test action string into a typed
/// [`UiAction`]: a `@dialog:*` or `@hud:*` built-in, a `view:<input_id>:<arg>`
/// event, or a `<mod_id>:<input_id>` mod action.
pub fn parse_ui_action(spec: &str) -> Option<UiAction> {
    if let Some((input_id, arg)) = parse_view_event(spec) {
        return Some(UiAction::View { input_id, arg });
    }
    if let Some(canonical) = parse_builtin_action(spec)
        && let Some(hud) = canonical.strip_prefix("@hud:")
    {
        return Some(UiAction::Hud(match hud {
            "pause" => HudAction::Pause,
            "solo" => HudAction::Solo,
            "stealth" => HudAction::Stealth,
            "minimap" => HudAction::Minimap,
            "swap_weapons" => HudAction::SwapWeapons,
            other => match other.split_once(':')? {
                ("lead", slot) => HudAction::Lead(slot.parse().ok()?),
                ("open", screen) => HudAction::Open(screen.to_string()),
                _ => return None,
            },
        }));
    }
    if let Some(canonical) = parse_builtin_action(spec) {
        let action = match canonical.as_str() {
            "@dialog:skip" => DialogAction::Skip,
            "@dialog:leave" => DialogAction::Leave,
            "@dialog:page_next" => DialogAction::PageNext,
            "@dialog:page_prev" => DialogAction::PagePrev,
            other => {
                let idx: u8 = other.strip_prefix("@dialog:reply:")?.parse().ok()?;
                DialogAction::Reply(idx)
            }
        };
        return Some(UiAction::Dialog(action));
    }
    let (mod_id, input_id) = parse_mod_input(spec)?;
    Some(UiAction::ModInput { mod_id, input_id })
}

fn strip_reply_number(raw: &str) -> &str {
    let trimmed = raw.trim_start();
    if let Some(dot) = trimmed.find(". ") {
        let prefix = &trimmed[..dot];
        if !prefix.is_empty() && prefix.bytes().all(|b| b.is_ascii_digit()) {
            return trimmed[dot + 2..].trim_start();
        }
    }
    trimmed
}

/// Validates and canonicalizes a reserved built-in `on_press` action starting
/// with `@` (`@dialog:reply:0`..`@dialog:reply:29`, `@dialog:skip`,
/// `@dialog:leave`, `@dialog:page_next`, `@dialog:page_prev`). Because mod IDs
/// only allow `[a-z0-9._-]`, `@` actions can never collide with mod inputs.
pub fn parse_builtin_action(spec: &str) -> Option<String> {
    let normalized = spec.trim().to_ascii_lowercase();
    let rest = normalized.strip_prefix('@')?;
    match rest {
        "dialog:skip" | "dialog:leave" | "dialog:page_next" | "dialog:page_prev" => {
            Some(normalized)
        }
        "hud:pause" | "hud:solo" | "hud:stealth" | "hud:minimap" | "hud:swap_weapons" => {
            Some(normalized)
        }
        "screen:close" | "screen:press" => Some(normalized),
        _ if rest.starts_with("screen:press:") => {
            let number: i32 = rest.strip_prefix("screen:press:")?.parse().ok()?;
            Some(format!("@screen:press:{number}"))
        }
        _ if rest.starts_with("hud:lead:") => {
            let slot: u8 = rest.strip_prefix("hud:lead:")?.parse().ok()?;
            (slot < HUD_LEAD_SLOTS).then(|| format!("@hud:lead:{slot}"))
        }
        _ if rest.starts_with("hud:open:") => {
            let screen = rest.strip_prefix("hud:open:")?;
            valid_key(screen).then_some(normalized.clone())
        }
        _ => {
            let idx_str = rest.strip_prefix("dialog:reply:")?;
            let idx: usize = idx_str.parse().ok()?;
            (idx < MAX_DIALOG_REPLIES).then(|| format!("@dialog:reply:{idx}"))
        }
    }
}

/// Parses and lowercases an `on_press` declared action input specification
/// (`"<sim_mod_id>:<input_id>"`).
pub fn parse_mod_input(spec: &str) -> Option<(String, String)> {
    let (raw_mod, raw_input) = spec.split_once(':')?;
    let mod_id = normalize_mod_id(raw_mod)?;
    let input_id = normalize_mod_id(raw_input)?;
    Some((mod_id, input_id))
}

fn valid_key(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && !s.starts_with('.')
        && !s.ends_with('.')
        && !s.contains("..")
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-' || b == b'.')
}

fn truncate_utf8(mut s: String, max_bytes: usize) -> String {
    if s.len() <= max_bytes {
        return s;
    }
    let mut end = max_bytes;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    s.truncate(end);
    s
}

fn clamp_value(value: BusValue) -> BusValue {
    match value {
        BusValue::Text(s) => BusValue::Text(truncate_utf8(s, MAX_MOD_BUS_TEXT_BYTES)),
        BusValue::Color([r, g, b]) => BusValue::Color([
            if r.is_finite() {
                r.clamp(0.0, 1.0)
            } else {
                0.0
            },
            if g.is_finite() {
                g.clamp(0.0, 1.0)
            } else {
                0.0
            },
            if b.is_finite() {
                b.clamp(0.0, 1.0)
            } else {
                0.0
            },
        ]),
        BusValue::Icon(icon) => BusValue::Icon(
            icon.map(|name| truncate_utf8(name, MAX_MOD_BUS_ICON_BYTES))
                .filter(|name| !name.is_empty()),
        ),
        BusValue::Vec2 { x, y, visible } => BusValue::Vec2 {
            x: if x.is_finite() { x } else { 0.0 },
            y: if y.is_finite() { y } else { 0.0 },
            visible: visible && x.is_finite() && y.is_finite(),
        },
        other => other,
    }
}

/// The longest texture name a mod may write with `bind_icon` (a resref).
pub const MAX_MOD_BUS_ICON_BYTES: usize = 16;
