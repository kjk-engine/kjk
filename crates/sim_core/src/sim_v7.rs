//! Sim ABI v7 host trait, typed mod settings values, validated command buffer,
//! and combat/mode-switch hook traits (PR 5.2).
//!
//! Lives in `sim_core` so `sim`, `wasm_host`, and `script_host` share the exact
//! same deterministic contract with zero circular dependencies.

use mod_abi::{
    CombatSheetView, CombatStepCtx, CombatantEntry, ConsumableEntry, ModeChangeCtx,
    RoundAnimResult, ScriptQueueHead, SimActorSummary, SimCmdAdvanceScriptAction,
    SimCmdApplyTempRoundMod, SimCmdCancelNavGoal, SimCmdDealCombatBlow, SimCmdEmitCombatLog,
    SimCmdEmitFloatingFeedback, SimCmdEmitModNotice, SimCmdFireScriptEvent, SimCmdForceLeap,
    SimCmdLayMine, SimCmdPlayCombatExchange, SimCmdRequestPause, SimCmdSetCombatUntil,
    SimCmdSetFighterTarget, SimCmdSetNavGoal, SimCmdStartCastPower, SimCmdSwitchWeaponSet,
    SimCmdUseConsumable, mod_setting_kind,
};

use crate::cold_cx::canon_f32;

/// Runtime typed value of one mod setting (`[settings.<key>]`, PR 5.2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SimSettingValue {
    Bool(bool),
    Int(i32),
    /// Canonical IEEE-754 `f32` bits (`canon_f32`).
    Float(u32),
    String(String),
    /// Choice value with its 0-based index among declared `choices` and its text.
    Choice {
        index: i32,
        value: String,
    },
}

impl SimSettingValue {
    #[inline]
    pub fn float(v: f32) -> Self {
        Self::Float(canon_f32(v))
    }

    #[inline]
    pub fn as_f32(&self) -> Option<f32> {
        match *self {
            Self::Float(bits) => Some(f32::from_bits(bits)),
            _ => None,
        }
    }

    #[inline]
    pub fn abi_kind(&self) -> u8 {
        match self {
            Self::Bool(_) => mod_setting_kind::BOOL,
            Self::Int(_) => mod_setting_kind::INT,
            Self::Float(_) => mod_setting_kind::FLOAT,
            Self::String(_) => mod_setting_kind::STRING,
            Self::Choice { .. } => mod_setting_kind::CHOICE,
        }
    }

    #[inline]
    pub fn abi_int_or_bits(&self) -> i32 {
        match *self {
            Self::Bool(b) => i32::from(b),
            Self::Int(i) => i,
            Self::Float(bits) => bits as i32,
            Self::String(_) => 0,
            Self::Choice { index, .. } => index,
        }
    }

    #[inline]
    pub fn abi_text(&self) -> Option<&str> {
        match self {
            Self::String(s) => Some(s.as_str()),
            Self::Choice { value, .. } => Some(value.as_str()),
            _ => None,
        }
    }
}

/// Default metadata entry for one `[settings.<key>]` declaration carried on `Hooks`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModSettingDefault {
    pub mod_index: u32,
    pub mod_id: String,
    pub key: String,
    pub default: SimSettingValue,
    pub choices: Vec<String>,
    pub sim_relevant: bool,
}

/// Decoded, bounds-checked command emitted via `"kjk_sim".emit_sim_cmd` or Rhai.
#[derive(Debug, Clone, PartialEq)]
pub enum ValidatedSimCmd {
    DealCombatBlow(SimCmdDealCombatBlow),
    PlayCombatExchange(SimCmdPlayCombatExchange),
    StartCastPower(SimCmdStartCastPower),
    UseConsumable(SimCmdUseConsumable),
    SetNavGoal(SimCmdSetNavGoal),
    CancelNavGoal(SimCmdCancelNavGoal),
    ForceLeap(SimCmdForceLeap),
    AdvanceScriptAction(SimCmdAdvanceScriptAction),
    FireScriptEvent(SimCmdFireScriptEvent),
    SetFighterTarget(SimCmdSetFighterTarget),
    SetCombatUntil(SimCmdSetCombatUntil),
    SwitchWeaponSet(SimCmdSwitchWeaponSet),
    ApplyTempRoundMod(SimCmdApplyTempRoundMod),
    EmitCombatLog(SimCmdEmitCombatLog),
    EmitFloatingFeedback(SimCmdEmitFloatingFeedback),
    RequestPause(SimCmdRequestPause),
    EmitModNotice {
        header: SimCmdEmitModNotice,
        payload: Vec<u8>,
    },
    LayMine(SimCmdLayMine),
}

impl ValidatedSimCmd {
    /// Whether this command is permitted during a zero-dt tactical pause
    /// (`Stage::ModPausedActions` or paused `Stage::ModModeSwitch`).
    pub fn pause_safe(&self) -> bool {
        matches!(
            self,
            Self::SetFighterTarget(_)
                | Self::SwitchWeaponSet(_)
                | Self::CancelNavGoal(_)
                | Self::EmitCombatLog(_)
                | Self::EmitFloatingFeedback(_)
                | Self::RequestPause(_)
                | Self::EmitModNotice { .. }
        )
    }
}

/// Structured combat log entry produced by `SimCmd::EmitCombatLog`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModCombatLogEntry {
    pub mod_index: u16,
    pub at_ms: u64,
    pub category: u16,
    pub actor: u32,
    pub target: u32,
    pub strref_or_key: u32,
    pub args: [i32; 6],
}

/// Structured floating feedback event produced by `SimCmd::EmitFloatingFeedback`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModFloatingFeedbackEntry {
    pub mod_index: u16,
    pub at_ms: u64,
    pub entity: u32,
    pub feedback_kind: u16,
    pub value: i32,
    pub strref_or_key: u32,
}

/// Structured combat choreography exchange produced by `SimCmd::PlayCombatExchange`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModCombatExchangeEntry {
    pub mod_index: u16,
    pub at_ms: u64,
    pub attacker: u32,
    pub target: u32,
    pub swing_row: u16,
    pub answer_row: u16,
    pub hit_ms: u16,
    pub duration_ms: u16,
    pub ranged_bolt: bool,
    pub bolt_style: u8,
    pub bolt_color: u8,
}

/// Deterministic host interface backing all `"kjk_sim"` ABI v7 imports.
pub trait SimV7Host {
    fn is_paused(&self) -> bool;
    fn list_active_combatants(&self, out: &mut Vec<CombatantEntry>);
    fn read_actor_summary(&self, entity_id: u32) -> Option<SimActorSummary>;
    fn read_combat_sheet(&self, entity_id: u32) -> Option<CombatSheetView>;
    fn has_feat(&self, entity_id: u32, feat_row: u16) -> Option<bool>;
    fn has_power(&self, entity_id: u32, spell_row: u16) -> Option<bool>;
    fn query_inventory_consumables(
        &self,
        entity_id: u32,
        kind_filter: u8,
        out: &mut Vec<ConsumableEntry>,
    );
    fn check_relation(&self, a: u32, b: u32) -> Option<i32>;
    fn has_los(&self, a: u32, b: u32) -> Option<bool>;
    /// Whether `observer` sees `other` now, as its perception list holds.
    /// `None` when the host cannot tell. A host without perception lists
    /// answers `None`, and a mod then treats `other` as seen.
    fn has_seen(&self, _observer: u32, _other: u32) -> Option<bool> {
        None
    }
    fn distance_m(&self, a: u32, b: u32) -> Option<f32>;
    fn query_round_anim(
        &self,
        attacker: u32,
        target: u32,
        feat_row: u16,
        answer: u8,
        variant_seed: u8,
    ) -> Option<RoundAnimResult>;
    fn read_script_queue_head(&self, entity_id: u32) -> Option<ScriptQueueHead>;
    fn read_component(
        &self,
        mod_index: u32,
        entity_id: u32,
        comp_index: u16,
    ) -> Result<Option<Vec<u8>>, i32>;
    /// Sets the calling mod's component `comp_index` on `entity_id` to
    /// `bytes`, or removes the row when `bytes` is `None`. A zero-size
    /// component is set with `Some(&[])`.
    fn write_component(
        &mut self,
        mod_index: u32,
        entity_id: u32,
        comp_index: u16,
        bytes: Option<&[u8]>,
    ) -> Result<(), i32>;
    fn rng_next_u32(&mut self, mod_index: u32) -> u32;
    fn read_mod_setting(&self, mod_index: u32, key: &str) -> Option<SimSettingValue>;
    /// Whether the seat calling the current `kjk_on_action` hook may command
    /// `actor`: the character that seat controls now (including a lent
    /// companion), or for the host's seat any party member no player controls.
    fn may_command(&self, _actor: u32) -> bool {
        false
    }
    fn emit_sim_cmd(&mut self, mod_index: u32, cmd: ValidatedSimCmd) -> Result<(), i32>;
    /// Runs `f` with the values, the events and the notices of the mod `mod_index`, for the
    /// capabilities `kjk.store@1` and `kjk.interop@1`. A host without them runs nothing.
    fn with_cold(&mut self, _mod_index: u32, _f: &mut dyn FnMut(&mut crate::cold_cx::ColdCx<'_>)) {}
    /// The call of a hook of the mod `mod_index` is over. When it failed, everything that it
    /// changed in `with_cold` is undone.
    fn end_cold(&mut self, _mod_index: u32, _is_good: bool) {}
}

/// Authority-only combat tick hook (`kjk_combat_tick`, ABI v7).
pub trait CombatTickHook: Send + Sync {
    fn combat_tick(&self, ctx: &CombatStepCtx, host: &mut dyn SimV7Host);
}

impl<F: Fn(&CombatStepCtx, &mut dyn SimV7Host) + Send + Sync> CombatTickHook for F {
    fn combat_tick(&self, ctx: &CombatStepCtx, host: &mut dyn SimV7Host) {
        self(ctx, host)
    }
}

/// Authority-only mode switch hook (`kjk_on_mode_change`, ABI v7).
pub trait ModeChangeHook: Send + Sync {
    fn on_mode_change(&self, ctx: &ModeChangeCtx, is_active: bool, host: &mut dyn SimV7Host);
}

impl<F: Fn(&ModeChangeCtx, bool, &mut dyn SimV7Host) + Send + Sync> ModeChangeHook for F {
    fn on_mode_change(&self, ctx: &ModeChangeCtx, is_active: bool, host: &mut dyn SimV7Host) {
        self(ctx, is_active, host)
    }
}
