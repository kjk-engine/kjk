//! Thin per-step bridge and function-pointer operations table connecting `sim`
//! and extracted ECS combat mode plugins (such as `combat_rtwp`) without
//! exposing `Level` or `scripts::Scripts` inside `sim_world`.

use std::collections::BTreeMap;

use bevy_ecs::prelude::{Entity, Resource, World};
use sim_core::SimId;
use sim_core::hooks::{
    ConsumableEntry, ScriptQueueHead, SimCmdAdvanceScriptAction, SimCmdFireScriptEvent,
    SimCmdForceLeap, SimCmdLayMine, SimCmdStartCastPower, SimCmdSwitchWeaponSet,
    SimCmdUseConsumable,
};

use crate::combat::sheet::{Blaster, Delivery, SaberShape, Weapon};
use crate::input::Seat;
use crate::mod_state::Feedback;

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

/// Per-step routing state populated by `sim` before native ECS combat mode
/// systems run.
///
/// Contains the step's active built-in combat modes, door-use flag, Pazaak
/// exclusions, and staged input actions.
#[derive(Resource, Debug, Clone, Default)]
pub struct ClassicStepView {
    /// Whether `sim` populated this view for the current stage.
    pub populated: bool,
    /// Whether a player opened, unlocked, or bashed a door in this step.
    pub door_used: bool,
    /// Active built-in `combat.action` mode indices eligible to tick this step.
    pub active_builtin_combat_modes: Vec<u16>,
    /// Actor IDs busy at a Pazaak table (excluded from combat ticks).
    pub pazaak_busy: Vec<u32>,
    /// True when every player-controlled seat is busy at a Pazaak table.
    pub all_seats_in_pazaak: bool,
    /// Staged `Action::Mod` and combat `Action::UseItem` inputs in arrival order.
    pub actions: Vec<ClassicInputAction>,
}

impl ClassicStepView {
    #[inline]
    pub fn clear(&mut self) {
        self.populated = false;
        self.door_used = false;
        self.active_builtin_combat_modes.clear();
        self.pazaak_busy.clear();
        self.all_seats_in_pazaak = false;
        self.actions.clear();
    }
}

/// One script-coupled or spawn-coupled command executed against `&mut World`
/// through [`ClassicSimOps::exec_script_cmd`] in exact emission order.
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
        duration_ms: u16,
        close: bool,
    },
    LobGrenade {
        actor: u32,
        target: u32,
        target_pos_m: [f32; 3],
        item_id: u32,
        spell_row: u16,
    },
    StartItemUse {
        actor: u32,
        target: u32,
        item_id: u32,
        spell_row: u16,
        impact_ms: u16,
        duration_ms: u16,
    },
    ApplyItemUse {
        actor: u32,
        target: u32,
        item_id: u32,
        spell_row: u16,
        instant: bool,
    },
    CancelItemExchange {
        actor: u32,
    },
    LayMine(SimCmdLayMine),
    SwitchWeaponSet(SimCmdSwitchWeaponSet),
    ForceLeap(SimCmdForceLeap),
    AdvanceScriptAction(SimCmdAdvanceScriptAction),
    FireScriptEvent(SimCmdFireScriptEvent),
}

/// Three `(class_row, level)` slots for an actor's career.
pub type CareerClasses = ([u8; 3], [u8; 3]);

/// Pair of `(seat_0_body, acting_body)` used for conversation participation checks.
pub type HostBodyPair = (Option<SimId>, Option<SimId>);

/// Predicate reporting whether a holder entity ID belongs to the active party.
pub type PartyMemberPredicate<'a> = &'a dyn Fn(u32) -> bool;

/// Returns `(is_talking, script_queue_len, npc_ai_style)` for one actor.
pub type ActorSummaryInfoFn = fn(&World, u32, u8, HostBodyPair) -> (bool, u16, i32);

/// Returns how many grenade deductions on `item_id` can succeed in one call:
/// `None` when absent, `Some(None)` when unlimited, `Some(Some(n))` when finite.
pub type GrenadeDeductionLimitFn = fn(&World, u32, u16) -> Option<Option<u16>>;

/// Searches script-inventory consumables lazily without building a full list.
pub type FindConsumableFn =
    fn(&World, u32, u8, bool, u32, PartyMemberPredicate<'_>) -> (bool, Option<ConsumableEntry>);

/// Executes one script-coupled command immediately against `&mut World`.
pub type ExecScriptCmdFn = fn(&mut World, &BTreeMap<u32, Entity>, u32, u64, ClassicScriptCmd);

/// Function-pointer table registered by `sim` so extracted ECS combat modes can
/// query script-backed state lazily and execute script-coupled commands in exact
/// emission order without depending on `sim`.
#[derive(Resource, Clone, Copy)]
pub struct ClassicSimOps {
    /// Apply the simulation's per-actor targeting and participation policy.
    pub actor_flags: fn(&World, u32, u16) -> u16,
    /// Reads `(is_talking, script_queue_len, npc_ai_style)` for one actor in a single lookup.
    pub actor_summary_info: ActorSummaryInfoFn,
    /// Reads up to three `(class_row, level)` entries from `scripts.state.careers`
    /// for `entity_id`, returning `None` when no career entry exists.
    pub careers: fn(&World, u32) -> Option<CareerClasses>,
    /// Returns true when `observer` currently perceives `other`.
    pub is_perceived: fn(&World, u32, u32) -> bool,
    /// Builds the front NWScript action queue entry for `entity_id`.
    pub script_queue_head: fn(&World, u32) -> ScriptQueueHead,
    /// Returns `(party.solo, party.restrict, pc_level)` from `Scripts`.
    pub party_info: fn(&World) -> (bool, bool, i32),
    /// Reports how many grenade deductions on `item_id` can succeed in one call.
    pub grenade_deduction_limit: GrenadeDeductionLimitFn,
    /// Searches script-inventory consumables lazily without building a full list.
    /// Returns `(any_script_entry_for_kind, matching_entry)`.
    pub find_consumable: FindConsumableFn,
    /// Executes one script-coupled command immediately against `&mut World`.
    pub exec_script_cmd: ExecScriptCmdFn,
    /// Takes `count` effect ids in a row from `scripts.state.next_effect` and
    /// returns the first, or `None` when the cell has too few left.
    pub alloc_effect_ids: fn(&mut World, u32) -> Option<u32>,
    /// Appends floating strref feedback entries into `Progressed::feedback`.
    pub push_feedback: fn(&mut World, Vec<Feedback>),
}
