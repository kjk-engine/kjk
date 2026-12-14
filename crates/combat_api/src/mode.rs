//! The `CombatMode` trait and its static `ModeDescription`.

use mod_abi::ActionCtx;
use mod_abi::sim_v7::{CombatStepCtx, ModeChangeCtx};
use sim_core::hooks::{ComponentLifetime, ComponentSize, ComponentSync, SimSettingValue};

use crate::{CombatWorld, ModeCaps};

/// First index in the reserved built-in combat mode range at the top of `u16`.
///
/// Profile mods receive indices starting at `0`. Built-in native modes occupy
/// `0xFF00..=0xFFFE` so they never collide with profile mod indices, while
/// `u16::MAX` remains reserved as the sentinel for view-only mods with no
/// simulation index.
pub const BUILTIN_INDEX_BASE: u16 = 0xFF00;

/// Last index in the reserved built-in combat mode range (`u16::MAX` stays free).
pub const BUILTIN_INDEX_MAX: u16 = 0xFFFE;

/// Whether `mod_index` falls in the reserved built-in combat mode range.
#[inline]
pub const fn is_builtin_index(mod_index: u16) -> bool {
    mod_index >= BUILTIN_INDEX_BASE && mod_index <= BUILTIN_INDEX_MAX
}

/// Animation driver requested by a native combat mode (`[presentation].anim_driver`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum ModeAnimDriver {
    #[default]
    JaHybrid,
    OdysseyNative,
}

/// One slot kind of KOTOR's personal action bar (`[client].hud_slots`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ModeHudSlot {
    ForcePowers,
    Medpacs,
    Stims,
    Shields,
    StimsAndShields,
    Grenades,
    Mines,
    GrenadesAndMines,
    Forms,
}

impl ModeHudSlot {
    /// KOTOR 1's 4-slot action bar layout.
    pub const K1_DEFAULT: &'static [ModeHudSlot] = &[
        ModeHudSlot::ForcePowers,
        ModeHudSlot::Medpacs,
        ModeHudSlot::StimsAndShields,
        ModeHudSlot::Mines,
    ];

    /// KOTOR 2's 6-slot action bar layout.
    pub const TSL_DEFAULT: &'static [ModeHudSlot] = &[
        ModeHudSlot::ForcePowers,
        ModeHudSlot::Medpacs,
        ModeHudSlot::Stims,
        ModeHudSlot::Shields,
        ModeHudSlot::GrenadesAndMines,
        ModeHudSlot::Forms,
    ];
}

/// One per-entity component table declared by a native combat mode.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModeComponentSpec {
    /// Stable component identifier, such as `"rtwp_actor"`.
    pub component_id: String,
    /// Zero-based local index within this mode (`0, 1, 2, ...`).
    pub local_index: u16,
    /// Fixed or variable byte size of each row.
    pub size: ComponentSize,
    /// Replication scope (`AllPeers` or `AuthorityOnly`).
    pub sync: ComponentSync,
    /// Lifecycle across area changes and save loads (`Entity`, `Area`, or `Game`).
    pub lifetime: ComponentLifetime,
}

/// Declared kind of a player-facing setting on a native combat mode.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModeSettingKind {
    Bool,
    Int,
    Float,
    String,
    Choice(Vec<String>),
}

/// One player-facing setting declared by a native combat mode.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModeSettingSpec {
    pub key: String,
    pub label: String,
    pub description: String,
    pub kind: ModeSettingKind,
    pub default: SimSettingValue,
    pub sim_relevant: bool,
}

impl ModeSettingSpec {
    /// Creates a boolean setting with `sim_relevant = true`.
    pub fn bool(
        key: impl Into<String>,
        default: bool,
        label: impl Into<String>,
        description: impl Into<String>,
    ) -> Self {
        Self {
            key: key.into(),
            label: label.into(),
            description: description.into(),
            kind: ModeSettingKind::Bool,
            default: SimSettingValue::Bool(default),
            sim_relevant: true,
        }
    }

    /// Creates a choice setting with `sim_relevant = true`.
    pub fn choice(
        key: impl Into<String>,
        choices: &[&str],
        default: &str,
        label: impl Into<String>,
        description: impl Into<String>,
    ) -> Self {
        let choices_owned: Vec<String> = choices.iter().map(|s| (*s).to_string()).collect();
        let index = choices_owned.iter().position(|c| c == default).unwrap_or(0) as i32;
        Self {
            key: key.into(),
            label: label.into(),
            description: description.into(),
            kind: ModeSettingKind::Choice(choices_owned),
            default: SimSettingValue::Choice {
                index,
                value: default.to_string(),
            },
            sim_relevant: true,
        }
    }

    /// Choice labels for `ModeSettingKind::Choice`, or empty otherwise.
    pub fn choices(&self) -> &[String] {
        match &self.kind {
            ModeSettingKind::Choice(choices) => choices,
            _ => &[],
        }
    }
}

/// How an input declared by a native combat mode is dispatched.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModeInputKind {
    /// Simulation action sent as `Action::Mod { mod_index, tag, payload }`.
    Action {
        tag: u16,
        /// When true, the action runs while paused in a zero-time step
        /// (`run_zero_dt`). Otherwise it resumes before running.
        pause_run_zero_dt: bool,
    },
    /// Client-side view input sampled into the view pressed bitmask.
    View { tag: u8 },
}

/// One player-facing or UI-triggered input declared by a native combat mode.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModeInputSpec {
    pub input_id: String,
    pub name: String,
    pub kind: ModeInputKind,
    pub default_key: Option<String>,
    pub default_gamepad: Option<String>,
    /// When true, default key and gamepad bindings apply only in KOTOR 2 (TSL).
    pub tsl_only_defaults: bool,
}

impl ModeInputSpec {
    /// Declares a pause-safe (`run_zero_dt`) simulation action input.
    pub fn action(input_id: impl Into<String>, name: impl Into<String>, tag: u16) -> Self {
        Self {
            input_id: input_id.into(),
            name: name.into(),
            kind: ModeInputKind::Action {
                tag,
                pause_run_zero_dt: true,
            },
            default_key: None,
            default_gamepad: None,
            tsl_only_defaults: false,
        }
    }

    /// Declares a client-side view input.
    pub fn view(input_id: impl Into<String>, name: impl Into<String>, tag: u8) -> Self {
        Self {
            input_id: input_id.into(),
            name: name.into(),
            kind: ModeInputKind::View { tag },
            default_key: None,
            default_gamepad: None,
            tsl_only_defaults: false,
        }
    }

    /// Sets the default keyboard binding string (for example `"Backspace"`).
    pub fn with_default_key(mut self, key: impl Into<String>) -> Self {
        self.default_key = Some(key.into());
        self
    }

    /// Sets the default gamepad chord string (for example `"X"` or `"LT"`).
    pub fn with_default_gamepad(mut self, pad: impl Into<String>) -> Self {
        self.default_gamepad = Some(pad.into());
        self
    }

    /// Restricts default key/gamepad bindings to KOTOR 2 (TSL).
    pub fn tsl_only_defaults(mut self) -> Self {
        self.tsl_only_defaults = true;
        self
    }
}

/// Static identity, capability, component, input, and settings metadata for a
/// native combat mode.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct ModeDescription {
    /// Stable mode identifier, used for component sections and settings.
    pub id: String,
    /// Mode version string, such as `"0.2.0"`.
    pub version: String,
    /// Full display name shown as a section heading on the Options page.
    pub name: String,
    /// Short mode title shown in the Combat Mode selector on the Options page.
    pub title: String,
    /// Engine stages the mode replaces and client parts it provides.
    pub caps: ModeCaps,
    /// Whether characters move on the ground only while this mode is active.
    pub ground_nav: bool,
    /// Whether a player can turn this mode on and off during play.
    pub switchable: bool,
    /// Animation driver requested while this mode is active.
    pub anim_driver: ModeAnimDriver,
    /// Action-bar slots for KOTOR 1 when this mode provides `ui.kotor_hud`.
    pub hud_slots_k1: Vec<ModeHudSlot>,
    /// Action-bar slots for KOTOR 2 when this mode provides `ui.kotor_hud`.
    pub hud_slots_tsl: Vec<ModeHudSlot>,
    /// Per-entity component tables declared by this mode.
    pub components: Vec<ModeComponentSpec>,
    /// Action tags that run while the game is paused (`run_zero_dt`).
    pub pause_action_tags: Vec<u16>,
    /// Inputs and default key/gamepad bindings declared by this mode.
    pub inputs: Vec<ModeInputSpec>,
    /// Player-facing settings and their defaults.
    pub settings: Vec<ModeSettingSpec>,
}

impl ModeDescription {
    /// Creates a mode description with the given identifier and version.
    pub fn new(id: impl Into<String>, version: impl Into<String>) -> Self {
        let id = id.into();
        Self {
            name: id.clone(),
            title: id.clone(),
            id,
            version: version.into(),
            caps: ModeCaps::NONE,
            ground_nav: false,
            switchable: true,
            anim_driver: ModeAnimDriver::JaHybrid,
            hud_slots_k1: Vec::new(),
            hud_slots_tsl: Vec::new(),
            components: Vec::new(),
            pause_action_tags: Vec::new(),
            inputs: Vec::new(),
            settings: Vec::new(),
        }
    }

    /// Sets the full display name used as the mode's Options section heading.
    pub fn with_name(mut self, name: impl Into<String>) -> Self {
        self.name = name.into();
        self
    }

    /// Sets the short mode title shown in the Combat Mode selector.
    pub fn with_title(mut self, title: impl Into<String>) -> Self {
        self.title = title.into();
        self
    }

    /// Sets the capabilities this mode replaces or provides.
    pub fn with_caps(mut self, caps: ModeCaps) -> Self {
        self.caps = caps;
        self
    }

    /// Sets whether characters move on the ground only while this mode is
    /// active.
    pub fn with_ground_nav(mut self, ground_nav: bool) -> Self {
        self.ground_nav = ground_nav;
        self
    }

    /// Sets whether a player can switch this mode on and off during play.
    pub fn with_switchable(mut self, switchable: bool) -> Self {
        self.switchable = switchable;
        self
    }

    /// Sets the animation driver requested by this mode.
    pub fn with_anim_driver(mut self, anim_driver: ModeAnimDriver) -> Self {
        self.anim_driver = anim_driver;
        self
    }

    /// Sets the KOTOR 1 and KOTOR 2 action-bar slot layouts.
    pub fn with_hud_slots(mut self, k1: &[ModeHudSlot], tsl: &[ModeHudSlot]) -> Self {
        self.hud_slots_k1 = k1.to_vec();
        self.hud_slots_tsl = tsl.to_vec();
        self
    }

    /// Action-bar slots for `tsl` (`true` for KOTOR 2, `false` for KOTOR 1).
    pub fn hud_slots(&self, tsl: bool) -> &[ModeHudSlot] {
        if tsl {
            &self.hud_slots_tsl
        } else {
            &self.hud_slots_k1
        }
    }

    /// Declares one per-entity component table owned by this mode.
    pub fn with_component(mut self, spec: ModeComponentSpec) -> Self {
        self.components.push(spec);
        self
    }

    /// Sets the action tags that run while the game is paused (`run_zero_dt`).
    pub fn with_pause_action_tags(mut self, tags: &[u16]) -> Self {
        self.pause_action_tags = tags.to_vec();
        self
    }

    /// Sets the inputs and default key/gamepad bindings declared by this mode.
    pub fn with_inputs(mut self, inputs: Vec<ModeInputSpec>) -> Self {
        self.inputs = inputs;
        self
    }

    /// Sets the player-facing settings declared by this mode.
    pub fn with_settings(mut self, settings: Vec<ModeSettingSpec>) -> Self {
        self.settings = settings;
        self
    }
}

/// One inventory item use forwarded to the active mode replacing `items.combat`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UseItemRequest {
    /// Consumable category from `mod_abi::sim_v7::consumable_kind`.
    pub kind: u8,
    /// Entity ID of the character using the item.
    pub actor: u32,
    /// Inventory item ID being used.
    pub item_id: u32,
    /// Entity ID of the target, or `NO_ID` for self-use.
    pub target: u32,
}

/// A native combat mode run by the simulation.
///
/// Each world created in a level gets its own instance from the level's
/// [`crate::CombatModeRegistry`]. State that must survive saves, replays, and
/// rollbacks lives in the mode's component rows accessed through
/// [`CombatWorld`].
pub trait CombatMode: Send + Sync {
    /// Returns the mode's static identity and capabilities.
    fn description(&self) -> ModeDescription;

    /// Runs once per authority tick in the `combat.mod` stage while this mode
    /// is active.
    fn tick(&mut self, ctx: &CombatStepCtx, world: &mut dyn CombatWorld);

    /// Handles one player action directed at this mode, including pause-safe
    /// actions during zero-time steps.
    fn on_action(&mut self, _ctx: &ActionCtx, _payload: &[u8], _world: &mut dyn CombatWorld) {}

    /// Handles one player inventory item use for a non-plot combat consumable
    /// while this mode replaces `items.combat`.
    ///
    /// Returns `true` when the mode accepted the item use.
    fn on_use_item(
        &mut self,
        _ctx: &ActionCtx,
        _item: UseItemRequest,
        _world: &mut dyn CombatWorld,
    ) -> bool {
        false
    }

    /// Runs on the authority when this mode turns on or off.
    fn on_mode_change(
        &mut self,
        _ctx: &ModeChangeCtx,
        _is_active: bool,
        _world: &mut dyn CombatWorld,
    ) {
    }
}
