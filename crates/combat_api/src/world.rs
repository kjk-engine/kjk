//! The `CombatWorld` trait through which a native combat mode reads world
//! state, accesses its own typed component rows, and queues validated commands.

use mod_abi::sim_v7::{
    CombatSheetView, CombatantEntry, ConsumableEntry, RoundAnimResult, ScriptQueueHead,
    SimActorSummary,
};
use sim_core::hooks::{SimSettingValue, ValidatedSimCmd};

use crate::ComponentRow;

/// Deterministic world interface passed to a native [`crate::CombatMode`].
///
/// The simulation scopes every call to the executing mode, so component rows,
/// random numbers, settings, and emitted commands belong to that mode without
/// the mode tracking its own index.
pub trait CombatWorld {
    /// Whether the world is currently in a zero-time paused step.
    fn is_paused(&self) -> bool;

    /// Every active combatant in the area, in the simulation's deterministic
    /// order.
    fn combatants(&self) -> &[CombatantEntry];

    /// Summary state of `entity`, which may be a fighting character or an
    /// attackable door or placeable.
    fn actor_summary(&self, entity: u32) -> Option<SimActorSummary>;

    /// Complete combat character sheet of `entity`.
    fn combat_sheet(&self, entity: u32) -> Option<CombatSheetView>;

    /// Whether `entity` knows `feat_row` (`feat.2da`).
    fn has_feat(&self, entity: u32, feat_row: u16) -> Option<bool>;

    /// Whether `entity` knows `spell_row` (`spells.2da`).
    fn has_power(&self, entity: u32, spell_row: u16) -> Option<bool>;

    /// Writes the usable consumable items carried by `entity` that match
    /// `kind_filter` (`mod_abi::sim_v7::consumable_kind`) into `out`.
    fn consumables(&self, entity: u32, kind_filter: u8, out: &mut Vec<ConsumableEntry>);

    /// Relation code (`mod_abi::sim_v7::relation`) describing how `b` stands
    /// toward `a`.
    fn relation(&self, a: u32, b: u32) -> Option<i32>;

    /// Whether `a` has an unobstructed line of sight to `b`.
    fn has_los(&self, a: u32, b: u32) -> Option<bool>;

    /// Whether `observer` currently perceives `other` in its perception list.
    /// Returns `None` when the host does not track perception lists.
    fn has_seen(&self, _observer: u32, _other: u32) -> Option<bool> {
        None
    }

    /// Distance in metres between `a` and `b`.
    fn distance_m(&self, a: u32, b: u32) -> Option<f32>;

    /// Paired combat animation rows for an exchange between `attacker` and
    /// `target`.
    fn round_anim(
        &self,
        attacker: u32,
        target: u32,
        feat_row: u16,
        answer: u8,
        variant_seed: u8,
    ) -> Option<RoundAnimResult>;

    /// Front entry of `entity`'s NWScript action queue.
    fn script_queue_head(&self, entity: u32) -> Option<ScriptQueueHead>;

    /// Reads the stored bytes of this mode's component `comp` on `entity`.
    fn read_component_bytes(&self, entity: u32, comp: u16) -> Result<Option<&[u8]>, i32>;

    /// Writes `bytes` into this mode's component `comp` on `entity`.
    fn write_component_bytes(&mut self, entity: u32, comp: u16, bytes: &[u8]) -> Result<(), i32>;

    /// Removes this mode's component `comp` from `entity`.
    fn remove_component(&mut self, entity: u32, comp: u16) -> Result<(), i32>;

    /// Draws the next deterministic 32-bit random number from this mode's
    /// stream.
    fn rng_next_u32(&mut self) -> u32;

    /// Runtime value of this mode's setting `key`, if present.
    fn setting(&self, key: &str) -> Option<&SimSettingValue>;

    /// Whether the seat calling the current action may command `actor`.
    fn may_command(&self, _actor: u32) -> bool {
        false
    }

    /// Queues one validated command for the simulation to apply after the call
    /// finishes.
    fn emit(&mut self, cmd: ValidatedSimCmd) -> Result<(), i32>;

    /// Consumes a grenade item and starts its throw animation without spawning
    /// its ballistic projectile yet.
    fn start_grenade_throw(
        &mut self,
        _actor: u32,
        _target: u32,
        _item_id: u32,
        _spell_row: u16,
        _release_ms: u16,
    ) -> Result<(), i32> {
        Err(mod_abi::wasm::SIM_ERR_NOT_FOUND)
    }

    /// Spawns a ballistic thrown grenade projectile from `actor` toward
    /// `target`, using `target_pos_m` when the target is absent.
    fn lob_grenade(
        &mut self,
        _actor: u32,
        _target: u32,
        _target_pos_m: [f32; 3],
        _spell_row: u16,
    ) -> Result<(), i32> {
        Err(mod_abi::wasm::SIM_ERR_NOT_FOUND)
    }
}

/// Typed component row access over any [`CombatWorld`].
pub trait CombatWorldExt: CombatWorld {
    /// Reads and decodes row `R` on `entity`, returning `None` when absent or
    /// malformed.
    #[inline]
    fn read_row<R: ComponentRow>(&self, entity: u32) -> Option<R> {
        let bytes = self.read_component_bytes(entity, R::INDEX).ok()??;
        R::decode_row(bytes)
    }

    /// Encodes and writes row `R` on `entity`.
    #[inline]
    fn write_row<R: ComponentRow>(&mut self, entity: u32, row: &R) -> Result<(), i32> {
        let bytes = row.encode_row();
        self.write_component_bytes(entity, R::INDEX, bytes.as_ref())
    }

    /// Removes row `R` from `entity`.
    #[inline]
    fn remove_row<R: ComponentRow>(&mut self, entity: u32) -> Result<(), i32> {
        self.remove_component(entity, R::INDEX)
    }
}

impl<W: CombatWorld + ?Sized> CombatWorldExt for W {}
