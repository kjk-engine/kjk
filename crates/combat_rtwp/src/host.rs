//! Per-call host wrapper over `&mut dyn SimV7Host`, the mod's index, and its
//! rule numbers.

use mod_abi::sim_v7::{
    CombatSheetView, CombatantEntry, ConsumableEntry, RoundAnimResult, ScriptQueueHead,
    SimActorSummary,
};
use mod_abi::wasm::{SIM_ERR_NOT_FOUND, SIM_ERR_PAUSED_FORBIDDEN};
use sim_core::hooks::{SimSettingValue, SimV7Host, ValidatedSimCmd};

use crate::Rules;

pub struct Host<'a> {
    inner: &'a mut dyn SimV7Host,
    mod_index: u32,
    rules: Rules,
}

impl<'a> Host<'a> {
    pub fn new(inner: &'a mut dyn SimV7Host, mod_index: u32, rules: Rules) -> Self {
        Self {
            inner,
            mod_index,
            rules,
        }
    }

    #[inline]
    pub fn rules(&self) -> &Rules {
        &self.rules
    }

    /// Whether the seat calling the current action hook may command `actor`.
    pub fn may_command(&self, actor: u32) -> bool {
        self.inner.may_command(actor)
    }

    /// Every character of the area with its side bits, in the host's
    /// deterministic order.
    pub fn combatants(&self) -> Vec<(u32, u16)> {
        let mut entries: Vec<CombatantEntry> = Vec::new();
        self.inner.list_active_combatants(&mut entries);
        entries
            .into_iter()
            .map(|entry| (entry.entity_id, entry.side_flags))
            .collect()
    }

    pub fn summary(&self, entity: u32) -> Option<SimActorSummary> {
        self.inner.read_actor_summary(entity)
    }

    pub fn sheet(&self, entity: u32) -> Option<CombatSheetView> {
        self.inner.read_combat_sheet(entity)
    }

    pub fn has_feat(&self, entity: u32, row: u16) -> bool {
        self.inner.has_feat(entity, row) == Some(true)
    }

    pub fn has_power(&self, entity: u32, row: u16) -> bool {
        self.inner.has_power(entity, row) == Some(true)
    }

    /// The first usable item of `kind` (`consumable_kind`) that `entity` carries.
    /// Kept for legacy item id `0` (version 1 save rows and old payloads).
    pub fn first_consumable(&self, entity: u32, kind: u8) -> Option<ConsumableEntry> {
        let mut items = Vec::new();
        self.inner
            .query_inventory_consumables(entity, kind, &mut items);
        items.first().copied()
    }

    /// Finds the exact item `item_id` of `kind` (`consumable_kind`) that `entity`
    /// carries, or falls back to [`Self::first_consumable`] when `item_id == 0`.
    pub fn find_consumable(&self, entity: u32, kind: u8, item_id: u32) -> Option<ConsumableEntry> {
        if item_id == 0 {
            return self.first_consumable(entity, kind);
        }
        let mut items = Vec::new();
        self.inner
            .query_inventory_consumables(entity, kind, &mut items);
        items
            .into_iter()
            .find(|entry| entry.item_id == item_id && entry.stack_count > 0)
    }

    /// How `b` stands to `a` (`relation`), or a negative error code.
    pub fn relation(&self, a: u32, b: u32) -> i32 {
        self.inner.check_relation(a, b).unwrap_or(SIM_ERR_NOT_FOUND)
    }

    pub fn los(&self, a: u32, b: u32) -> bool {
        self.inner.has_los(a, b) == Some(true)
    }

    /// Whether `observer` sees `other` now. A host that cannot tell counts
    /// `other` as seen.
    pub fn seen(&self, observer: u32, other: u32) -> bool {
        self.inner.has_seen(observer, other).unwrap_or(true)
    }

    /// The distance between two characters in whole centimetres, or `None` when
    /// either is missing.
    pub fn distance_cm(&self, a: u32, b: u32) -> Option<i32> {
        let metres = self.inner.distance_m(a, b)?;
        (metres.is_finite() && metres >= 0.0)
            .then_some((metres * 100.0).clamp(0.0, 2_000_000_000.0) as i32)
    }

    /// Queries the paired combat animation rows for an exchange.
    /// `answer`: `0 = Parry`, `1 = Dodge`, `2 = Damage`.
    pub fn round_anim(
        &self,
        attacker: u32,
        target: u32,
        feat: u16,
        answer: u8,
        seed: u8,
    ) -> Option<RoundAnimResult> {
        self.inner
            .query_round_anim(attacker, target, feat, answer, seed)
    }

    pub fn script_head(&self, entity: u32) -> Option<ScriptQueueHead> {
        self.inner.read_script_queue_head(entity)
    }

    /// Reads the component `comp` of `entity` into `out` and returns its length,
    /// or 0 when the character has no row.
    pub fn read_component(&self, entity: u32, comp: u16, out: &mut [u8]) -> usize {
        match self.inner.read_component(self.mod_index, entity, comp) {
            Ok(Some(bytes)) => {
                let n = bytes.len().min(out.len());
                out[..n].copy_from_slice(&bytes[..n]);
                n
            }
            _ => 0,
        }
    }

    pub fn write_component(&mut self, entity: u32, comp: u16, bytes: &[u8]) -> i32 {
        match self
            .inner
            .write_component(self.mod_index, entity, comp, Some(bytes))
        {
            Ok(()) => 0,
            Err(code) => code,
        }
    }

    /// Removes the component `comp` from `entity`.
    pub fn remove_component(&mut self, entity: u32, comp: u16) -> i32 {
        match self
            .inner
            .write_component(self.mod_index, entity, comp, None)
        {
            Ok(()) => 0,
            Err(code) => code,
        }
    }

    pub fn rng(&mut self) -> u32 {
        self.inner.rng_next_u32(self.mod_index)
    }

    /// A die of `sides` sides, from 1 to `sides`. A die of 0 sides rolls 0.
    pub fn roll(&mut self, sides: u32) -> u32 {
        if sides == 0 {
            0
        } else {
            self.rng() % sides + 1
        }
    }

    /// `count` dice of `sides` sides added together.
    pub fn roll_dice(&mut self, count: u32, sides: u32) -> i32 {
        let mut sum = 0i32;
        for _ in 0..count {
            sum += self.roll(sides) as i32;
        }
        sum
    }

    /// A `bool` setting of the mode, or `default` when none is set.
    pub fn setting_bool(&self, key: &str, default: bool) -> bool {
        match self.inner.read_mod_setting(self.mod_index, key) {
            Some(SimSettingValue::Bool(b)) => b,
            _ => default,
        }
    }

    /// Whether the `choice` or `string` setting `key` reads `value`.
    pub fn setting_is(&self, key: &str, value: &str) -> bool {
        self.inner
            .read_mod_setting(self.mod_index, key)
            .is_some_and(|v| v.abi_text() == Some(value))
    }

    /// An `int` or integer-valued `choice` setting of the mode, or `default`.
    pub fn setting_int(&self, key: &str, default: i32) -> i32 {
        match self.inner.read_mod_setting(self.mod_index, key) {
            Some(SimSettingValue::Int(v)) => v,
            Some(SimSettingValue::Choice { value, .. } | SimSettingValue::String(value)) => {
                value.trim().parse::<i32>().unwrap_or(default)
            }
            _ => default,
        }
    }

    /// Emits one `ValidatedSimCmd` and returns the host's status: 0, or a
    /// negative `SIM_ERR_*` code. Commands that are not pause-safe are refused
    /// while the host is paused.
    pub fn emit(&mut self, cmd: ValidatedSimCmd) -> i32 {
        if self.inner.is_paused() && !cmd.pause_safe() {
            return SIM_ERR_PAUSED_FORBIDDEN;
        }
        match self.inner.emit_sim_cmd(self.mod_index, cmd) {
            Ok(()) => 0,
            Err(code) => code,
        }
    }
}
