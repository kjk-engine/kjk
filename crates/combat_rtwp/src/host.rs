//! Per-call host wrapper over either the native ECS host ([`EcsHost`]) or a
//! [`SimV7Host`] mock used by unit tests.

use mod_abi::sim_v7::{
    CombatSheetView, CombatantEntry, ConsumableEntry, RoundAnimResult, ScriptQueueHead,
    SimActorSummary, SimSettingValue, ValidatedSimCmd,
};
use mod_abi::wasm::{SIM_ERR_NOT_FOUND, SIM_ERR_PAUSED_FORBIDDEN};
use sim_core::ComponentRow;
use sim_core::hooks::SimV7Host;

use crate::Rules;
use crate::ecs::{DeferredActorMut, EcsHost};
use combat_rtwp_types::MOD_INDEX;

/// Backing storage behind [`Host`]. Production simulation always uses
/// [`HostInner::Ecs`]. Unit tests may drive [`crate::ClassicMode`] against an
/// in-memory [`SimV7Host`] mock through [`HostInner::V7`].
enum HostInner<'a> {
    Ecs(Box<EcsHost<'a>>),
    V7 {
        host: &'a mut dyn SimV7Host,
        mod_index: u32,
        /// Optional mock callback hooks for grenade throw tests over `SimV7Host`.
        grenades: Option<&'a mut dyn GrenadeTestSink>,
    },
}

/// Optional test-only sink used by unit mocks that run [`crate::ClassicMode`]
/// without a full ECS world and need to observe `start_grenade_throw` /
/// `lob_grenade`.
pub trait GrenadeTestSink {
    fn start_grenade_throw(
        &mut self,
        actor: u32,
        target: u32,
        item_id: u32,
        spell_row: u16,
        release_ms: u16,
    ) -> Result<(), i32>;

    fn lob_grenade(
        &mut self,
        actor: u32,
        target: u32,
        target_pos_m: [f32; 3],
        spell_row: u16,
    ) -> Result<(), i32>;
}

pub struct Host<'a> {
    inner: HostInner<'a>,
    rules: Rules,
}

impl<'a> Host<'a> {
    pub(crate) fn from_ecs(inner: EcsHost<'a>, rules: Rules) -> Self {
        Self {
            inner: HostInner::Ecs(Box::new(inner)),
            rules,
        }
    }

    pub(crate) fn set_caller_seat(&mut self, seat: Option<sim_world::Seat>) {
        if let HostInner::Ecs(h) = &mut self.inner {
            h.set_caller_seat(seat);
        }
    }

    pub(crate) fn finish_ecs(self) -> Vec<DeferredActorMut> {
        match self.inner {
            HostInner::Ecs(h) => h.finish(),
            HostInner::V7 { .. } => Vec::new(),
        }
    }

    pub(crate) fn from_v7(
        host: &'a mut dyn SimV7Host,
        grenades: Option<&'a mut dyn GrenadeTestSink>,
        rules: Rules,
    ) -> Self {
        Self {
            inner: HostInner::V7 {
                host,
                mod_index: u32::from(MOD_INDEX),
                grenades,
            },
            rules,
        }
    }

    #[inline]
    pub fn rules(&self) -> &Rules {
        &self.rules
    }

    /// Whether the seat calling the current action may command `actor`.
    pub fn may_command(&self, actor: u32) -> bool {
        match &self.inner {
            HostInner::Ecs(h) => h.may_command(actor),
            HostInner::V7 { host, .. } => host.may_command(actor),
        }
    }

    /// Every character of the area with its side bits, in deterministic order.
    pub fn combatants(&self) -> Vec<(u32, u16)> {
        match &self.inner {
            HostInner::Ecs(h) => h
                .combatants()
                .iter()
                .map(|entry| (entry.entity_id, entry.side_flags))
                .collect(),
            HostInner::V7 { host, .. } => {
                let mut entries: Vec<CombatantEntry> = Vec::new();
                host.list_active_combatants(&mut entries);
                entries
                    .into_iter()
                    .map(|entry| (entry.entity_id, entry.side_flags))
                    .collect()
            }
        }
    }

    pub fn summary(&self, entity: u32) -> Option<SimActorSummary> {
        match &self.inner {
            HostInner::Ecs(h) => h.actor_summary(entity),
            HostInner::V7 { host, .. } => host.read_actor_summary(entity),
        }
    }

    pub fn sheet(&self, entity: u32) -> Option<CombatSheetView> {
        match &self.inner {
            HostInner::Ecs(h) => h.combat_sheet(entity),
            HostInner::V7 { host, .. } => host.read_combat_sheet(entity),
        }
    }

    pub fn has_feat(&self, entity: u32, row: u16) -> bool {
        match &self.inner {
            HostInner::Ecs(h) => h.has_feat(entity, row) == Some(true),
            HostInner::V7 { host, .. } => host.has_feat(entity, row) == Some(true),
        }
    }

    pub fn has_power(&self, entity: u32, row: u16) -> bool {
        match &self.inner {
            HostInner::Ecs(h) => h.has_power(entity, row) == Some(true),
            HostInner::V7 { host, .. } => host.has_power(entity, row) == Some(true),
        }
    }

    /// The first usable item of `kind` (`consumable_kind`) that `entity` has.
    /// Kept for legacy item id `0` (version 1 save rows and old payloads).
    pub fn first_consumable(&self, entity: u32, kind: u8) -> Option<ConsumableEntry> {
        let mut items = Vec::new();
        match &self.inner {
            HostInner::Ecs(h) => h.consumables(entity, kind, &mut items),
            HostInner::V7 { host, .. } => {
                host.query_inventory_consumables(entity, kind, &mut items)
            }
        }
        items.first().copied()
    }

    /// Finds the exact item `item_id` of `kind` (`consumable_kind`) for `entity`,
    /// or falls back to [`Self::first_consumable`] when `item_id == 0`.
    pub fn find_consumable(&self, entity: u32, kind: u8, item_id: u32) -> Option<ConsumableEntry> {
        if item_id == 0 {
            return self.first_consumable(entity, kind);
        }
        let mut items = Vec::new();
        match &self.inner {
            HostInner::Ecs(h) => h.consumables(entity, kind, &mut items),
            HostInner::V7 { host, .. } => {
                host.query_inventory_consumables(entity, kind, &mut items)
            }
        }
        items
            .into_iter()
            .find(|entry| entry.item_id == item_id && entry.stack_count > 0)
    }

    /// How `b` stands to `a` (`relation`), or a negative error code.
    pub fn relation(&self, a: u32, b: u32) -> i32 {
        match &self.inner {
            HostInner::Ecs(h) => h.relation(a, b).unwrap_or(SIM_ERR_NOT_FOUND),
            HostInner::V7 { host, .. } => host.check_relation(a, b).unwrap_or(SIM_ERR_NOT_FOUND),
        }
    }

    pub fn los(&self, a: u32, b: u32) -> bool {
        match &self.inner {
            HostInner::Ecs(h) => h.has_los(a, b) == Some(true),
            HostInner::V7 { host, .. } => host.has_los(a, b) == Some(true),
        }
    }

    /// Whether `observer` sees `other` now. A host that cannot tell counts
    /// `other` as seen.
    pub fn seen(&self, observer: u32, other: u32) -> bool {
        match &self.inner {
            HostInner::Ecs(h) => h.has_seen(observer, other).unwrap_or(true),
            HostInner::V7 { host, .. } => host.has_seen(observer, other).unwrap_or(true),
        }
    }

    /// The distance between two characters in whole centimetres, or `None` when
    /// either is missing.
    pub fn distance_cm(&self, a: u32, b: u32) -> Option<i32> {
        let metres = match &self.inner {
            HostInner::Ecs(h) => h.distance_m(a, b)?,
            HostInner::V7 { host, .. } => host.distance_m(a, b)?,
        };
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
        match &self.inner {
            HostInner::Ecs(h) => h.round_anim(attacker, target, feat, answer, seed),
            HostInner::V7 { host, .. } => {
                host.query_round_anim(attacker, target, feat, answer, seed)
            }
        }
    }

    pub fn script_head(&self, entity: u32) -> Option<ScriptQueueHead> {
        match &self.inner {
            HostInner::Ecs(h) => h.script_queue_head(entity),
            HostInner::V7 { host, .. } => host.read_script_queue_head(entity),
        }
    }

    /// Reads and decodes a typed component row of `entity`.
    pub fn read_row<R: ComponentRow>(&self, entity: u32) -> Option<R> {
        match &self.inner {
            HostInner::Ecs(h) => h
                .read_component_bytes(entity, R::LOCAL_INDEX)
                .ok()
                .flatten()
                .and_then(R::decode),
            HostInner::V7 {
                host, mod_index, ..
            } => host
                .read_component(*mod_index, entity, R::LOCAL_INDEX)
                .ok()
                .flatten()
                .and_then(|bytes| R::decode(&bytes)),
        }
    }

    /// Encodes and writes a typed component row on `entity`, returning 0 or a
    /// negative `SIM_ERR_*` code.
    pub fn write_row<R: ComponentRow>(&mut self, entity: u32, row: &R) -> i32 {
        let mut buf = Vec::with_capacity(R::MAX_LEN);
        row.encode(&mut buf);
        let result = match &mut self.inner {
            HostInner::Ecs(h) => h.write_component_bytes(entity, R::LOCAL_INDEX, Some(&buf)),
            HostInner::V7 {
                host, mod_index, ..
            } => host.write_component(*mod_index, entity, R::LOCAL_INDEX, Some(&buf)),
        };
        match result {
            Ok(()) => 0,
            Err(code) => code,
        }
    }

    /// Removes a typed component row from `entity`, returning 0 or a negative
    /// `SIM_ERR_*` code.
    pub fn remove_row<R: ComponentRow>(&mut self, entity: u32) -> i32 {
        let result = match &mut self.inner {
            HostInner::Ecs(h) => h.write_component_bytes(entity, R::LOCAL_INDEX, None),
            HostInner::V7 {
                host, mod_index, ..
            } => host.write_component(*mod_index, entity, R::LOCAL_INDEX, None),
        };
        match result {
            Ok(()) => 0,
            Err(code) => code,
        }
    }

    pub fn rng(&mut self) -> u32 {
        match &mut self.inner {
            HostInner::Ecs(h) => h.rng_next_u32(),
            HostInner::V7 {
                host, mod_index, ..
            } => host.rng_next_u32(*mod_index),
        }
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
        match &self.inner {
            HostInner::Ecs(h) => match h.setting(key) {
                Some(SimSettingValue::Bool(b)) => *b,
                _ => default,
            },
            HostInner::V7 {
                host, mod_index, ..
            } => match host.read_mod_setting(*mod_index, key) {
                Some(SimSettingValue::Bool(b)) => b,
                _ => default,
            },
        }
    }

    /// Whether the `choice` or `string` setting `key` reads `value`.
    pub fn setting_is(&self, key: &str, value: &str) -> bool {
        match &self.inner {
            HostInner::Ecs(h) => h.setting(key).is_some_and(|v| v.abi_text() == Some(value)),
            HostInner::V7 {
                host, mod_index, ..
            } => host
                .read_mod_setting(*mod_index, key)
                .is_some_and(|v| v.abi_text() == Some(value)),
        }
    }

    /// An `int` or integer-valued `choice` setting of the mode, or `default`.
    pub fn setting_int(&self, key: &str, default: i32) -> i32 {
        let parse = |val: &SimSettingValue| match val {
            SimSettingValue::Int(v) => *v,
            SimSettingValue::Choice { value, .. } | SimSettingValue::String(value) => {
                value.trim().parse::<i32>().unwrap_or(default)
            }
            _ => default,
        };
        match &self.inner {
            HostInner::Ecs(h) => h.setting(key).map_or(default, parse),
            HostInner::V7 {
                host, mod_index, ..
            } => host
                .read_mod_setting(*mod_index, key)
                .as_ref()
                .map_or(default, parse),
        }
    }

    /// Emits one `ValidatedSimCmd` and returns 0 or a negative `SIM_ERR_*` code.
    pub fn emit(&mut self, cmd: ValidatedSimCmd) -> i32 {
        let paused = match &self.inner {
            HostInner::Ecs(h) => h.is_paused(),
            HostInner::V7 { host, .. } => host.is_paused(),
        };
        if paused && !cmd.pause_safe() {
            return SIM_ERR_PAUSED_FORBIDDEN;
        }
        let result = match &mut self.inner {
            HostInner::Ecs(h) => h.emit(cmd),
            HostInner::V7 {
                host, mod_index, ..
            } => host.emit_sim_cmd(*mod_index, cmd),
        };
        match result {
            Ok(()) => 0,
            Err(code) => code,
        }
    }

    /// Consumes a grenade item and starts its throw animation without spawning
    /// the ballistic projectile yet.
    pub fn start_grenade_throw(
        &mut self,
        actor: u32,
        target: u32,
        item_id: u32,
        spell_row: u16,
        release_ms: u16,
    ) -> i32 {
        let paused = match &self.inner {
            HostInner::Ecs(h) => h.is_paused(),
            HostInner::V7 { host, .. } => host.is_paused(),
        };
        if paused {
            return SIM_ERR_PAUSED_FORBIDDEN;
        }
        let result = match &mut self.inner {
            HostInner::Ecs(h) => {
                h.start_grenade_throw(actor, target, item_id, spell_row, release_ms)
            }
            HostInner::V7 {
                host,
                mod_index,
                grenades,
            } => {
                if let Some(sink) = grenades.as_deref_mut() {
                    sink.start_grenade_throw(actor, target, item_id, spell_row, release_ms)
                } else {
                    host.emit_sim_cmd(
                        *mod_index,
                        ValidatedSimCmd::UseConsumable(mod_abi::sim_v7::SimCmdUseConsumable {
                            kind: mod_abi::sim_v7::sim_cmd::USE_CONSUMABLE,
                            flags: 0,
                            actor,
                            target,
                            item_id,
                            spell_row,
                            pad: 0,
                        }),
                    )
                }
            }
        };
        match result {
            Ok(()) => 0,
            Err(code) => code,
        }
    }

    /// Spawns a ballistic thrown grenade projectile from `actor` toward
    /// `target`, using `target_pos_m` when the target is absent.
    pub fn lob_grenade(
        &mut self,
        actor: u32,
        target: u32,
        target_pos_m: [f32; 3],
        spell_row: u16,
    ) -> i32 {
        let paused = match &self.inner {
            HostInner::Ecs(h) => h.is_paused(),
            HostInner::V7 { host, .. } => host.is_paused(),
        };
        if paused {
            return SIM_ERR_PAUSED_FORBIDDEN;
        }
        let result = match &mut self.inner {
            HostInner::Ecs(h) => h.lob_grenade(actor, target, target_pos_m, spell_row),
            HostInner::V7 { grenades, .. } => {
                if let Some(sink) = grenades.as_deref_mut() {
                    sink.lob_grenade(actor, target, target_pos_m, spell_row)
                } else {
                    Ok(())
                }
            }
        };
        match result {
            Ok(()) => 0,
            Err(code) => code,
        }
    }
}
