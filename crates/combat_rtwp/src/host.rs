//! Per-call host wrapper over the native ECS host ([`EcsHost`]), plus an
//! optional `mock-host` feature variant wrapping a test [`SimV7Host`] mock.

#[cfg(feature = "mock-host")]
use mod_abi::sim_v7::CombatantEntry;
use mod_abi::sim_v7::{
    CombatSheetView, ConsumableEntry, RoundAnimResult, ScriptQueueHead, SimActorSummary,
};
use mod_abi::wasm::{SIM_ERR_NOT_FOUND, SIM_ERR_PAUSED_FORBIDDEN};
use sim_core::ComponentRow;
#[cfg(feature = "mock-host")]
use sim_core::hooks::SimV7Host;
use sim_core::hooks::{SimSettingValue, ValidatedSimCmd};

use crate::Rules;
use crate::ecs::{ClassicCmd, EcsHost};
#[cfg(feature = "mock-host")]
use combat_rtwp_types::MOD_INDEX;

#[cfg(feature = "mock-host")]
#[allow(clippy::large_enum_variant)]
enum HostInner<'a> {
    Ecs(EcsHost<'a>),
    V7 {
        host: &'a mut dyn SimV7Host,
        mod_index: u32,
    },
}

/// Outcome of requesting a staged Classic item use or grenade throw from the host.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ItemUseStatus {
    /// Action accepted and item availability confirmed; stage `pending_item`.
    Started,
    /// Action completed immediately on a mock V7 host without staging `pending_item`.
    #[cfg(feature = "mock-host")]
    Applied,
    /// Unpaused call, but the item is absent or exhausted in this call.
    Exhausted,
    /// Host rejected the command (for example while paused).
    Refused(i32),
}

pub struct Host<'a> {
    #[cfg(feature = "mock-host")]
    inner: HostInner<'a>,
    #[cfg(not(feature = "mock-host"))]
    inner: EcsHost<'a>,
    rules: Rules,
}

impl<'a> Host<'a> {
    #[inline]
    pub(crate) fn from_ecs(inner: EcsHost<'a>, rules: Rules) -> Self {
        Self {
            #[cfg(feature = "mock-host")]
            inner: HostInner::Ecs(inner),
            #[cfg(not(feature = "mock-host"))]
            inner,
            rules,
        }
    }

    #[inline]
    pub(crate) fn set_caller_seat(&mut self, seat: Option<sim_world::Seat>) {
        #[cfg(feature = "mock-host")]
        if let HostInner::Ecs(h) = &mut self.inner {
            h.set_caller_seat(seat);
        }
        #[cfg(not(feature = "mock-host"))]
        self.inner.set_caller_seat(seat);
    }

    #[inline]
    pub(crate) fn finish_ecs(self) -> Vec<ClassicCmd> {
        #[cfg(feature = "mock-host")]
        match self.inner {
            HostInner::Ecs(h) => h.finish(),
            HostInner::V7 { .. } => Vec::new(),
        }
        #[cfg(not(feature = "mock-host"))]
        self.inner.finish()
    }

    #[cfg(feature = "mock-host")]
    pub(crate) fn from_v7(host: &'a mut dyn SimV7Host, rules: Rules) -> Self {
        Self {
            inner: HostInner::V7 {
                host,
                mod_index: u32::from(MOD_INDEX),
            },
            rules,
        }
    }

    #[inline]
    pub fn rules(&self) -> &Rules {
        &self.rules
    }

    /// Whether the seat calling the current action may command `actor`.
    #[inline]
    pub fn may_command(&self, actor: u32) -> bool {
        #[cfg(feature = "mock-host")]
        match &self.inner {
            HostInner::Ecs(h) => h.may_command(actor),
            HostInner::V7 { host, .. } => host.may_command(actor),
        }
        #[cfg(not(feature = "mock-host"))]
        self.inner.may_command(actor)
    }

    /// Every character of the area with its side bits, in deterministic order.
    pub fn combatants(&self) -> Vec<(u32, u16)> {
        #[cfg(feature = "mock-host")]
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
        #[cfg(not(feature = "mock-host"))]
        self.inner
            .combatants()
            .iter()
            .map(|entry| (entry.entity_id, entry.side_flags))
            .collect()
    }

    #[inline]
    pub fn summary(&self, entity: u32) -> Option<SimActorSummary> {
        #[cfg(feature = "mock-host")]
        match &self.inner {
            HostInner::Ecs(h) => h.actor_summary(entity),
            HostInner::V7 { host, .. } => host.read_actor_summary(entity),
        }
        #[cfg(not(feature = "mock-host"))]
        self.inner.actor_summary(entity)
    }

    #[inline]
    pub fn sheet(&self, entity: u32) -> Option<CombatSheetView> {
        #[cfg(feature = "mock-host")]
        match &self.inner {
            HostInner::Ecs(h) => h.combat_sheet(entity),
            HostInner::V7 { host, .. } => host.read_combat_sheet(entity),
        }
        #[cfg(not(feature = "mock-host"))]
        self.inner.combat_sheet(entity)
    }

    #[inline]
    pub fn has_feat(&self, entity: u32, row: u16) -> bool {
        #[cfg(feature = "mock-host")]
        match &self.inner {
            HostInner::Ecs(h) => h.has_feat(entity, row) == Some(true),
            HostInner::V7 { host, .. } => host.has_feat(entity, row) == Some(true),
        }
        #[cfg(not(feature = "mock-host"))]
        {
            self.inner.has_feat(entity, row) == Some(true)
        }
    }

    #[inline]
    pub fn has_power(&self, entity: u32, row: u16) -> bool {
        #[cfg(feature = "mock-host")]
        match &self.inner {
            HostInner::Ecs(h) => h.has_power(entity, row) == Some(true),
            HostInner::V7 { host, .. } => host.has_power(entity, row) == Some(true),
        }
        #[cfg(not(feature = "mock-host"))]
        {
            self.inner.has_power(entity, row) == Some(true)
        }
    }

    /// Finds the exact item `item_id` of `kind` (`consumable_kind`) for `entity`,
    /// or returns the first usable item of `kind` when `item_id == 0`.
    pub fn find_consumable(&self, entity: u32, kind: u8, item_id: u32) -> Option<ConsumableEntry> {
        #[cfg(feature = "mock-host")]
        match &self.inner {
            HostInner::Ecs(h) => h.find_consumable(entity, kind, item_id),
            HostInner::V7 { host, .. } => {
                let mut items = Vec::new();
                host.query_inventory_consumables(entity, kind, &mut items);
                if item_id == 0 {
                    items.first().copied()
                } else {
                    items
                        .into_iter()
                        .find(|entry| entry.item_id == item_id && entry.stack_count > 0)
                }
            }
        }
        #[cfg(not(feature = "mock-host"))]
        self.inner.find_consumable(entity, kind, item_id)
    }

    /// How `b` stands to `a` (`relation`), or a negative error code.
    #[inline]
    pub fn relation(&self, a: u32, b: u32) -> i32 {
        #[cfg(feature = "mock-host")]
        match &self.inner {
            HostInner::Ecs(h) => h.relation(a, b).unwrap_or(SIM_ERR_NOT_FOUND),
            HostInner::V7 { host, .. } => host.check_relation(a, b).unwrap_or(SIM_ERR_NOT_FOUND),
        }
        #[cfg(not(feature = "mock-host"))]
        self.inner.relation(a, b).unwrap_or(SIM_ERR_NOT_FOUND)
    }

    #[inline]
    pub fn los(&self, a: u32, b: u32) -> bool {
        #[cfg(feature = "mock-host")]
        match &self.inner {
            HostInner::Ecs(h) => h.has_los(a, b) == Some(true),
            HostInner::V7 { host, .. } => host.has_los(a, b) == Some(true),
        }
        #[cfg(not(feature = "mock-host"))]
        {
            self.inner.has_los(a, b) == Some(true)
        }
    }

    /// Whether `observer` sees `other` now. A host that cannot tell counts
    /// `other` as seen.
    #[inline]
    pub fn seen(&self, observer: u32, other: u32) -> bool {
        #[cfg(feature = "mock-host")]
        match &self.inner {
            HostInner::Ecs(h) => h.has_seen(observer, other).unwrap_or(true),
            HostInner::V7 { host, .. } => host.has_seen(observer, other).unwrap_or(true),
        }
        #[cfg(not(feature = "mock-host"))]
        self.inner.has_seen(observer, other).unwrap_or(true)
    }

    /// The distance between two characters in whole centimetres, or `None` when
    /// either is missing.
    pub fn distance_cm(&self, a: u32, b: u32) -> Option<i32> {
        #[cfg(feature = "mock-host")]
        let metres = match &self.inner {
            HostInner::Ecs(h) => h.distance_m(a, b)?,
            HostInner::V7 { host, .. } => host.distance_m(a, b)?,
        };
        #[cfg(not(feature = "mock-host"))]
        let metres = self.inner.distance_m(a, b)?;
        (metres.is_finite() && metres >= 0.0)
            .then_some((metres * 100.0).clamp(0.0, 2_000_000_000.0) as i32)
    }

    /// Queries the paired combat animation rows for an exchange.
    /// `answer`: `0 = Parry`, `1 = Dodge`, `2 = Damage`.
    #[inline]
    pub fn round_anim(
        &self,
        attacker: u32,
        target: u32,
        feat: u16,
        answer: u8,
        seed: u8,
    ) -> Option<RoundAnimResult> {
        #[cfg(feature = "mock-host")]
        match &self.inner {
            HostInner::Ecs(h) => h.round_anim(attacker, target, feat, answer, seed),
            HostInner::V7 { host, .. } => {
                host.query_round_anim(attacker, target, feat, answer, seed)
            }
        }
        #[cfg(not(feature = "mock-host"))]
        self.inner.round_anim(attacker, target, feat, answer, seed)
    }

    #[inline]
    pub fn script_head(&self, entity: u32) -> Option<ScriptQueueHead> {
        #[cfg(feature = "mock-host")]
        match &self.inner {
            HostInner::Ecs(h) => h.script_queue_head(entity),
            HostInner::V7 { host, .. } => host.read_script_queue_head(entity),
        }
        #[cfg(not(feature = "mock-host"))]
        self.inner.script_queue_head(entity)
    }

    /// Reads and decodes a typed component row of `entity`.
    pub fn read_row<R: ComponentRow>(&self, entity: u32) -> Option<R> {
        #[cfg(feature = "mock-host")]
        match &self.inner {
            HostInner::Ecs(h) => h
                .read_component_bytes(entity, R::INDEX)
                .ok()
                .flatten()
                .and_then(R::decode_row),
            HostInner::V7 { host, mod_index } => host
                .read_component(*mod_index, entity, R::INDEX)
                .ok()
                .flatten()
                .and_then(|bytes| R::decode_row(&bytes)),
        }
        #[cfg(not(feature = "mock-host"))]
        self.inner
            .read_component_bytes(entity, R::INDEX)
            .ok()
            .flatten()
            .and_then(R::decode_row)
    }

    /// Encodes and writes a typed component row on `entity`, returning 0 or a
    /// negative `SIM_ERR_*` code.
    pub fn write_row<R: ComponentRow>(&mut self, entity: u32, row: &R) -> i32 {
        let encoded = row.encode_row();
        let bytes = encoded.as_ref();
        #[cfg(feature = "mock-host")]
        let result = match &mut self.inner {
            HostInner::Ecs(h) => h.write_component_bytes(entity, R::INDEX, Some(bytes)),
            HostInner::V7 { host, mod_index } => {
                host.write_component(*mod_index, entity, R::INDEX, Some(bytes))
            }
        };
        #[cfg(not(feature = "mock-host"))]
        let result = self
            .inner
            .write_component_bytes(entity, R::INDEX, Some(bytes));
        match result {
            Ok(()) => 0,
            Err(code) => code,
        }
    }

    /// Removes a typed component row from `entity`, returning 0 or a negative
    /// `SIM_ERR_*` code.
    pub fn remove_row<R: ComponentRow>(&mut self, entity: u32) -> i32 {
        #[cfg(feature = "mock-host")]
        let result = match &mut self.inner {
            HostInner::Ecs(h) => h.write_component_bytes(entity, R::INDEX, None),
            HostInner::V7 { host, mod_index } => {
                host.write_component(*mod_index, entity, R::INDEX, None)
            }
        };
        #[cfg(not(feature = "mock-host"))]
        let result = self.inner.write_component_bytes(entity, R::INDEX, None);
        match result {
            Ok(()) => 0,
            Err(code) => code,
        }
    }

    #[inline]
    pub fn rng(&mut self) -> u32 {
        #[cfg(feature = "mock-host")]
        match &mut self.inner {
            HostInner::Ecs(h) => h.rng_next_u32(),
            HostInner::V7 { host, mod_index } => host.rng_next_u32(*mod_index),
        }
        #[cfg(not(feature = "mock-host"))]
        self.inner.rng_next_u32()
    }

    /// A die of `sides` sides, from 1 to `sides`. A die of 0 sides rolls 0.
    #[inline]
    pub fn roll(&mut self, sides: u32) -> u32 {
        if sides == 0 {
            0
        } else {
            self.rng() % sides + 1
        }
    }

    /// `count` dice of `sides` sides added together.
    #[inline]
    pub fn roll_dice(&mut self, count: u32, sides: u32) -> i32 {
        let mut sum = 0i32;
        for _ in 0..count {
            sum += self.roll(sides) as i32;
        }
        sum
    }

    /// A `bool` setting of the mode, or `default` when none is set.
    #[inline]
    pub fn setting_bool(&self, key: &str, default: bool) -> bool {
        #[cfg(feature = "mock-host")]
        match &self.inner {
            HostInner::Ecs(h) => match h.setting(key) {
                Some(SimSettingValue::Bool(b)) => *b,
                _ => default,
            },
            HostInner::V7 { host, mod_index } => match host.read_mod_setting(*mod_index, key) {
                Some(SimSettingValue::Bool(b)) => b,
                _ => default,
            },
        }
        #[cfg(not(feature = "mock-host"))]
        match self.inner.setting(key) {
            Some(SimSettingValue::Bool(b)) => *b,
            _ => default,
        }
    }

    /// Whether the `choice` or `string` setting `key` reads `value`.
    #[inline]
    pub fn setting_is(&self, key: &str, value: &str) -> bool {
        #[cfg(feature = "mock-host")]
        match &self.inner {
            HostInner::Ecs(h) => h.setting(key).is_some_and(|v| v.abi_text() == Some(value)),
            HostInner::V7 { host, mod_index } => host
                .read_mod_setting(*mod_index, key)
                .is_some_and(|v| v.abi_text() == Some(value)),
        }
        #[cfg(not(feature = "mock-host"))]
        self.inner
            .setting(key)
            .is_some_and(|v| v.abi_text() == Some(value))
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
        #[cfg(feature = "mock-host")]
        match &self.inner {
            HostInner::Ecs(h) => h.setting(key).map_or(default, parse),
            HostInner::V7 { host, mod_index } => host
                .read_mod_setting(*mod_index, key)
                .as_ref()
                .map_or(default, parse),
        }
        #[cfg(not(feature = "mock-host"))]
        self.inner.setting(key).map_or(default, parse)
    }

    /// Emits one `ValidatedSimCmd` and returns 0 or a negative `SIM_ERR_*` code.
    pub fn emit(&mut self, cmd: ValidatedSimCmd) -> i32 {
        #[cfg(feature = "mock-host")]
        let paused = match &self.inner {
            HostInner::Ecs(h) => h.is_paused(),
            HostInner::V7 { host, .. } => host.is_paused(),
        };
        #[cfg(not(feature = "mock-host"))]
        let paused = self.inner.is_paused();
        if paused && !cmd.pause_safe() {
            return SIM_ERR_PAUSED_FORBIDDEN;
        }
        #[cfg(feature = "mock-host")]
        let result = match &mut self.inner {
            HostInner::Ecs(h) => h.emit(cmd),
            HostInner::V7 { host, mod_index } => host.emit_sim_cmd(*mod_index, cmd),
        };
        #[cfg(not(feature = "mock-host"))]
        let result = self.inner.emit(cmd);
        match result {
            Ok(()) => 0,
            Err(code) => code,
        }
    }

    /// Starts a grenade throw animation without deducting the item or spawning
    /// the ballistic projectile yet.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn start_grenade_throw(
        &mut self,
        actor: u32,
        target: u32,
        item_id: u32,
        spell_row: u16,
        release_ms: u16,
        duration_ms: u16,
        close: bool,
    ) -> ItemUseStatus {
        #[cfg(feature = "mock-host")]
        let paused = match &self.inner {
            HostInner::Ecs(h) => h.is_paused(),
            HostInner::V7 { host, .. } => host.is_paused(),
        };
        #[cfg(not(feature = "mock-host"))]
        let paused = self.inner.is_paused();
        if paused {
            return ItemUseStatus::Refused(SIM_ERR_PAUSED_FORBIDDEN);
        }
        #[cfg(feature = "mock-host")]
        match &mut self.inner {
            HostInner::Ecs(h) => h.start_grenade_throw(
                actor,
                target,
                item_id,
                spell_row,
                release_ms,
                duration_ms,
                close,
            ),
            HostInner::V7 { host, mod_index } => match host.emit_sim_cmd(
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
            ) {
                Ok(()) => ItemUseStatus::Applied,
                Err(code) => ItemUseStatus::Refused(code),
            },
        }
        #[cfg(not(feature = "mock-host"))]
        self.inner.start_grenade_throw(
            actor,
            target,
            item_id,
            spell_row,
            release_ms,
            duration_ms,
            close,
        )
    }

    /// Deducts one grenade and spawns its ballistic projectile from `actor`
    /// toward `target`, using `target_pos_m` when the target is absent.
    pub fn lob_grenade(
        &mut self,
        actor: u32,
        target: u32,
        target_pos_m: [f32; 3],
        item_id: u32,
        spell_row: u16,
    ) -> i32 {
        #[cfg(feature = "mock-host")]
        let paused = match &self.inner {
            HostInner::Ecs(h) => h.is_paused(),
            HostInner::V7 { host, .. } => host.is_paused(),
        };
        #[cfg(not(feature = "mock-host"))]
        let paused = self.inner.is_paused();
        if paused {
            return SIM_ERR_PAUSED_FORBIDDEN;
        }
        #[cfg(feature = "mock-host")]
        let result = match &mut self.inner {
            HostInner::Ecs(h) => h.lob_grenade(actor, target, target_pos_m, item_id, spell_row),
            HostInner::V7 { .. } => Ok(()),
        };
        #[cfg(not(feature = "mock-host"))]
        let result = self
            .inner
            .lob_grenade(actor, target, target_pos_m, item_id, spell_row);
        match result {
            Ok(()) => 0,
            Err(code) => code,
        }
    }

    /// Starts an animated consumable use without deducting the item or
    /// applying its spell impact yet.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn start_item_use(
        &mut self,
        actor: u32,
        target: u32,
        item_id: u32,
        spell_row: u16,
        impact_ms: u16,
        duration_ms: u16,
    ) -> ItemUseStatus {
        #[cfg(feature = "mock-host")]
        let paused = match &self.inner {
            HostInner::Ecs(h) => h.is_paused(),
            HostInner::V7 { host, .. } => host.is_paused(),
        };
        #[cfg(not(feature = "mock-host"))]
        let paused = self.inner.is_paused();
        if paused {
            return ItemUseStatus::Refused(SIM_ERR_PAUSED_FORBIDDEN);
        }
        #[cfg(feature = "mock-host")]
        match &mut self.inner {
            HostInner::Ecs(h) => {
                h.start_item_use(actor, target, item_id, spell_row, impact_ms, duration_ms)
            }
            HostInner::V7 { host, mod_index } => match host.emit_sim_cmd(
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
            ) {
                Ok(()) => ItemUseStatus::Applied,
                Err(code) => ItemUseStatus::Refused(code),
            },
        }
        #[cfg(not(feature = "mock-host"))]
        self.inner
            .start_item_use(actor, target, item_id, spell_row, impact_ms, duration_ms)
    }

    /// Deducts one consumable item and applies its spell impact script and
    /// audio without starting a new animation exchange.
    pub(crate) fn apply_item_use(
        &mut self,
        actor: u32,
        target: u32,
        item_id: u32,
        spell_row: u16,
        instant: bool,
    ) -> i32 {
        #[cfg(feature = "mock-host")]
        let paused = match &self.inner {
            HostInner::Ecs(h) => h.is_paused(),
            HostInner::V7 { host, .. } => host.is_paused(),
        };
        #[cfg(not(feature = "mock-host"))]
        let paused = self.inner.is_paused();
        if paused {
            return SIM_ERR_PAUSED_FORBIDDEN;
        }
        #[cfg(feature = "mock-host")]
        let result = match &mut self.inner {
            HostInner::Ecs(h) => h.apply_item_use(actor, target, item_id, spell_row, instant),
            HostInner::V7 { host, mod_index } => {
                if instant {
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
                } else {
                    Ok(())
                }
            }
        };
        #[cfg(not(feature = "mock-host"))]
        let result = self
            .inner
            .apply_item_use(actor, target, item_id, spell_row, instant);
        match result {
            Ok(()) => 0,
            Err(code) => code,
        }
    }

    /// Clears any active item-use or grenade-throw exchange started by `actor`.
    pub(crate) fn cancel_item_exchange(&mut self, actor: u32) -> i32 {
        #[cfg(feature = "mock-host")]
        let paused = match &self.inner {
            HostInner::Ecs(h) => h.is_paused(),
            HostInner::V7 { host, .. } => host.is_paused(),
        };
        #[cfg(not(feature = "mock-host"))]
        let paused = self.inner.is_paused();
        if paused {
            return SIM_ERR_PAUSED_FORBIDDEN;
        }
        #[cfg(feature = "mock-host")]
        let result = match &mut self.inner {
            HostInner::Ecs(h) => h.cancel_item_exchange(actor),
            HostInner::V7 { .. } => Ok(()),
        };
        #[cfg(not(feature = "mock-host"))]
        let result = self.inner.cancel_item_exchange(actor);
        match result {
            Ok(()) => 0,
            Err(code) => code,
        }
    }
}
