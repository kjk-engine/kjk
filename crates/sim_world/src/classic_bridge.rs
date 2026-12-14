//! Thin per-step view and deferred script request queue bridging `sim` and
//! native ECS combat modes (such as `combat_rtwp`) without exposing `Level`
//! or `scripts::Scripts` inside `sim_world`.

use std::collections::{BTreeMap, BTreeSet};

use bevy_ecs::prelude::Resource;
use sim_core::hooks::{
    ConsumableEntry, ScriptQueueHead, SimCmdAdvanceScriptAction, SimCmdApplyTempRoundMod,
    SimCmdFireScriptEvent, SimCmdForceLeap, SimCmdLayMine, SimCmdPlayCombatExchange,
    SimCmdStartCastPower, SimCmdSwitchWeaponSet, SimCmdUseConsumable,
};

use crate::ground_nav::CombatExchange;
use crate::input::Seat;

/// One `Action::Mod` input staged by `sim` for an extracted ECS mode system.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClassicModAction {
    pub seat: Seat,
    pub mod_index: u16,
    pub tag: u16,
    pub payload: Vec<u8>,
    pub mod_inputs: u64,
    pub passes_break: bool,
}

/// One combat `Action::UseItem` staged by `sim` for the active `items.combat` mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClassicUseItem {
    pub seat: Seat,
    pub mod_index: u16,
    pub kind: u8,
    pub actor: u32,
    pub item_id: u32,
    pub target: u32,
    pub mod_inputs: u64,
}

/// Thin read-only snapshot of script-backed and module-backed state populated
/// by `sim` immediately before `combat_rtwp`'s ECS systems execute.
///
/// Only populated when Classic mode is active or transitioning; stays empty
/// during normal real-time ticks.
#[derive(Resource, Debug, Clone, Default)]
pub struct ClassicStepView {
    /// Whether `sim` populated this view for the current stage.
    pub populated: bool,
    /// Whether a minigame is active.
    pub in_minigame: bool,
    /// Whether a player opened, unlocked, or bashed a door in this step.
    pub door_used: bool,
    /// Whether the party is in solo mode (`scripts.state.party.solo`).
    pub party_solo: bool,
    /// Whether the party is in restricted suit mode (`scripts.state.party.restrict`).
    pub party_restrict: bool,
    /// Main character level (`scripts.state.pc_level()`).
    pub pc_level: i32,
    /// Whether the active level has a script library (for consumable fallback).
    pub has_script_library: bool,
    /// Active `items.combat` provider mod index, if any.
    pub items_combat_provider: Option<u16>,
    /// Per-companion AI style (`scripts.state.party.ai_styles`).
    pub ai_styles: BTreeMap<u32, u8>,
    /// Per-actor class career entries (`scripts.state.careers`).
    pub careers: BTreeMap<u32, Vec<(u8, u8)>>,
    /// Per-observer seen entity sets (`scripts.state.perceived`).
    pub perceived_seen: BTreeMap<u32, BTreeSet<u32>>,
    /// Front NWScript action queue entry per actor (`scripts.state.actions`).
    pub script_heads: BTreeMap<u32, ScriptQueueHead>,
    /// Actor IDs currently participating in a conversation.
    pub talking_actors: BTreeSet<u32>,
    /// Actor IDs busy at a Pazaak table (excluded from combat ticks).
    pub pazaak_busy: Vec<u32>,
    /// True when every player-controlled seat is busy at a Pazaak table.
    pub all_seats_in_pazaak: bool,
    /// Shared party bag consumables (sorted by `item_id`).
    pub party_consumables: Vec<ConsumableEntry>,
    /// Non-party actor consumables keyed by actor ID (sorted by `item_id`).
    pub actor_consumables: BTreeMap<u32, Vec<ConsumableEntry>>,
    /// Staged `Action::Mod` inputs for the current stage.
    pub mod_actions: Vec<ClassicModAction>,
    /// Staged combat `Action::UseItem` inputs for the current stage.
    pub use_items: Vec<ClassicUseItem>,
}

impl ClassicStepView {
    pub fn clear(&mut self) {
        self.populated = false;
        self.in_minigame = false;
        self.door_used = false;
        self.party_solo = false;
        self.party_restrict = false;
        self.pc_level = 0;
        self.has_script_library = false;
        self.items_combat_provider = None;
        self.ai_styles.clear();
        self.careers.clear();
        self.perceived_seen.clear();
        self.script_heads.clear();
        self.talking_actors.clear();
        self.pazaak_busy.clear();
        self.all_seats_in_pazaak = false;
        self.party_consumables.clear();
        self.actor_consumables.clear();
        self.mod_actions.clear();
        self.use_items.clear();
    }
}

/// One script-coupled or spawn-coupled command emitted by `combat_rtwp` during
/// `Stage::ModCombat` and executed by `sim` at the end of `Stage::ModCombat`.
#[derive(Debug, Clone)]
pub enum ClassicScriptCmd {
    StartCastPower(SimCmdStartCastPower),
    UseConsumable(SimCmdUseConsumable),
    StartGrenadeThrow {
        actor: u32,
        target: u32,
        item_id: u32,
        spell_row: u16,
        release_ms: u16,
    },
    LobGrenade {
        actor: u32,
        target: u32,
        target_pos_m: [f32; 3],
        spell_row: u16,
    },
    LayMine(SimCmdLayMine),
    SwitchWeaponSet(SimCmdSwitchWeaponSet),
    ForceLeap(SimCmdForceLeap),
    AdvanceScriptAction(SimCmdAdvanceScriptAction),
    FireScriptEvent(SimCmdFireScriptEvent),
    /// Replicated exchange preserved in relative order after a preceding cast,
    /// consumable, grenade, or leap command emitted in the same tick.
    PushExchange(CombatExchange),
    /// Temporary round modifier preserved in relative order after a preceding
    /// cast or grenade command emitted in the same tick.
    ApplyTempRoundMod {
        mod_index: u32,
        cmd: SimCmdApplyTempRoundMod,
    },
    /// Combat exchange visual update preserved in relative order when a
    /// preceding script command modifies `acting` or facing in the same tick.
    ApplyExchangeVisual {
        mod_index: u32,
        cmd: SimCmdPlayCombatExchange,
    },
}

/// Queue of deferred script-coupled commands emitted by `combat_rtwp` in
/// `Stage::ModCombat` and drained by `sim` before `Stage::CombatBolts`.
#[derive(Resource, Debug, Clone, Default)]
pub struct ClassicScriptQueue {
    pub mod_index: u32,
    pub cmds: Vec<ClassicScriptCmd>,
}

impl ClassicScriptQueue {
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.cmds.is_empty()
    }

    pub fn clear(&mut self) {
        self.cmds.clear();
    }
}
