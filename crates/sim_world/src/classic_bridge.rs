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

use crate::combat::sheet::{Blaster, Delivery, SaberShape, Weapon};
use crate::ground_nav::CombatExchange;
use crate::input::Seat;

/// Maximum valid damage value accepted from `SimCmd::DealCombatBlow`.
pub const MAX_MOD_BLOW_DAMAGE: i32 = 100_000;

/// Maximum duration (ms) accepted for `SimCmd::PlayCombatExchange`.
pub const MAX_EXCHANGE_DURATION_MS: u32 = 10_000;

/// Default duration (ms) used when `SimCmd::PlayCombatExchange::duration_ms == 0`.
pub const DEFAULT_EXCHANGE_DURATION_MS: u32 = 1_500;

/// Maximum forward lookahead (ms) accepted for `SimCmd::SetCombatUntil` and
/// `SimCmd::ApplyTempRoundMod::expires_ms`.
pub const MAX_TEMP_MOD_DURATION_MS: u64 = 120_000;

/// Largest change one `ApplyTempRoundMod` makes to defense, attack, saves, or damage.
pub const MAX_TEMP_MOD_DELTA: i16 = 50;

/// Largest change one `ApplyTempRoundMod` makes to attacks per round.
pub const MAX_TEMP_ATTACKS_DELTA: i16 = 5;

/// `CREATURE_SIZE_MEDIUM`, the size of a character with no template.
pub const CREATURE_SIZE_MEDIUM: u8 = 3;

/// Default melee reach in metres.
pub const DEFAULT_MELEE_REACH_M: f32 = 2.0;

/// Default ranged reach in metres when `baseitems.2da` specifies 0.
pub const DEFAULT_RANGED_REACH_M: f32 = 20.0;

/// Maximum `ApplyTempRoundMod` shield pool points.
pub const MAX_TEMP_SHIELD_POINTS: u16 = 500;

/// Encodes a weapon [`Delivery`] as its ABI v7 byte tag.
#[inline]
pub fn delivery_to_u8(delivery: Delivery) -> u8 {
    match delivery {
        Delivery::Unarmed => 1,
        Delivery::Baton => 2,
        Delivery::Melee => 3,
        Delivery::Saber(_) => 4,
        Delivery::Blaster(_) => 5,
    }
}

/// Decodes an ABI v7 delivery byte tag into a [`Delivery`].
#[inline]
pub fn u8_to_delivery(code: u8) -> Option<Delivery> {
    match code {
        1 => Some(Delivery::Unarmed),
        2 => Some(Delivery::Baton),
        3 => Some(Delivery::Melee),
        4 => Some(Delivery::Saber(SaberShape::Single)),
        5 => Some(Delivery::Blaster(Blaster::Pistol)),
        _ => None,
    }
}

/// How far `weapon` reaches in metres.
#[inline]
pub fn weapon_reach_m(weapon: &Weapon) -> f32 {
    if !weapon.delivery.ranged() {
        return DEFAULT_MELEE_REACH_M;
    }
    let reach = match weapon.reach_m {
        0 => Weapon::reach_of(weapon.base_item),
        reach => reach,
    };
    if reach > 0 {
        f32::from(reach)
    } else {
        DEFAULT_RANGED_REACH_M
    }
}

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

/// Ordered union of staged inputs for an extracted ECS combat mode so relative
/// order between `Action::Mod` and `Action::UseItem` is preserved exactly.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClassicInputAction {
    Mod(ClassicModAction),
    UseItem(ClassicUseItem),
}

/// Thin snapshot of script-backed and module-backed state populated by `sim`
/// immediately before extracted ECS combat mode systems execute.
///
/// Only populated when a built-in combat mode is active, transitioning, or
/// receiving inputs; stays empty during normal real-time ticks.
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
    /// Whether the active level has a script library.
    pub has_script_library: bool,
    /// Active `items.combat` provider mod index, if any.
    pub items_combat_provider: Option<u16>,
    /// Active built-in `combat.action` mode indices eligible to tick this step.
    pub active_builtin_combat_modes: Vec<u16>,
    /// Per-companion AI style (`scripts.state.party.ai_styles`).
    pub ai_styles: BTreeMap<u32, i32>,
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
    /// Shared unequipped party bag consumables (sorted by `item_id`).
    pub party_consumables: Vec<ConsumableEntry>,
    /// Per-actor consumables keyed by actor ID (all items for non-party actors,
    /// equipped items for party actors; sorted by `item_id`).
    pub actor_consumables: BTreeMap<u32, Vec<ConsumableEntry>>,
    /// Staged `Action::Mod` and combat `Action::UseItem` inputs in arrival order.
    pub actions: Vec<ClassicInputAction>,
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
        self.active_builtin_combat_modes.clear();
        self.ai_styles.clear();
        self.careers.clear();
        self.perceived_seen.clear();
        self.script_heads.clear();
        self.talking_actors.clear();
        self.pazaak_busy.clear();
        self.all_seats_in_pazaak = false;
        self.party_consumables.clear();
        self.actor_consumables.clear();
        self.actions.clear();
    }
}

/// One script-coupled or spawn-coupled command emitted by an extracted ECS
/// combat mode during `Stage::ModCombat` and executed by `sim` at the end of
/// `Stage::ModCombat`.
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

/// Queue of deferred script-coupled commands emitted by extracted ECS combat
/// modes in `Stage::ModCombat` and drained by `sim` before `Stage::CombatBolts`.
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
