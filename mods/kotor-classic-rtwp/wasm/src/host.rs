//! Safe wrappers of the `"kjk_sim"` imports of Sim ABI v7.
//!
//! The host writes each answer into the module's memory with the layout of
//! the `#[repr(C)]` types of `mod_abi::sim_v7`, so a wrapper passes a
//! pointer to a value of that type and checks the byte count it returns.

use core::mem::size_of;

use mod_abi::sim_v7::{
    CombatSheetView, CombatantEntry, ConsumableEntry, ModSettingHeader, RoundAnimResult,
    ScriptQueueHead, SimActorSummary, mod_setting_kind,
};

#[link(wasm_import_module = "kjk_sim")]
unsafe extern "C" {
    #[link_name = "list_active_combatants_from"]
    fn import_list_active_combatants_from(start: i32, out: *mut CombatantEntry, cap: i32) -> i32;
    #[link_name = "read_actor_summary"]
    fn import_read_actor_summary(entity: i32, out: *mut SimActorSummary) -> i32;
    #[link_name = "read_combat_sheet"]
    fn import_read_combat_sheet(entity: i32, out: *mut CombatSheetView) -> i32;
    #[link_name = "has_feat"]
    fn import_has_feat(entity: i32, row: i32) -> i32;
    #[link_name = "has_power"]
    fn import_has_power(entity: i32, row: i32) -> i32;
    #[link_name = "query_inventory_consumables"]
    fn import_query_inventory_consumables(
        entity: i32,
        kind: i32,
        out: *mut ConsumableEntry,
        cap: i32,
    ) -> i32;
    #[link_name = "check_relation"]
    fn import_check_relation(a: i32, b: i32) -> i32;
    #[link_name = "has_los"]
    fn import_has_los(a: i32, b: i32) -> i32;
    #[link_name = "has_seen"]
    fn import_has_seen(observer: i32, other: i32) -> i32;
    #[link_name = "distance_m"]
    fn import_distance_m(a: i32, b: i32) -> f32;
    #[link_name = "query_round_anim"]
    fn import_query_round_anim(
        attacker: i32,
        target: i32,
        feat: i32,
        answer: i32,
        seed: i32,
        out: *mut RoundAnimResult,
    ) -> i32;
    #[link_name = "read_script_queue_head"]
    fn import_read_script_queue_head(entity: i32, out: *mut ScriptQueueHead) -> i32;
    #[link_name = "read_component"]
    fn import_read_component(entity: i32, comp: i32, out: *mut u8, cap: i32) -> i32;
    #[link_name = "write_component"]
    fn import_write_component(entity: i32, comp: i32, bytes: *const u8, len: i32) -> i32;
    #[link_name = "rng_next_u32"]
    fn import_rng_next_u32() -> i32;
    #[link_name = "read_mod_setting"]
    fn import_read_mod_setting(key: *const u8, key_len: i32, out: *mut u8, cap: i32) -> i32;
    #[link_name = "may_command"]
    fn import_may_command(actor: i32) -> i32;
    #[link_name = "emit_sim_cmd"]
    fn import_emit_sim_cmd(cmd: *const u8, len: i32) -> i32;
}

/// Whether the seat calling the current `kjk_on_action` hook may command
/// `actor`.
pub fn may_command(actor: u32) -> bool {
    unsafe { import_may_command(actor as i32) == 1 }
}

/// Calls `read` with a pointer to a default `T`, and returns the value when
/// the host wrote all of it.
fn read_struct<T: Default>(read: impl FnOnce(*mut T) -> i32) -> Option<T> {
    let mut value = T::default();
    (read(&raw mut value) == size_of::<T>() as i32).then_some(value)
}

/// Reads one page of characters in the area starting at `start`, returning
/// `(written, total_count)`.
pub fn combatants_page(start: usize, out: &mut [CombatantEntry]) -> (usize, usize) {
    let total = unsafe {
        import_list_active_combatants_from(start as i32, out.as_mut_ptr(), out.len() as i32)
    };
    if total <= 0 {
        return (0, 0);
    }
    let total = total as usize;
    let remaining = total.saturating_sub(start);
    (remaining.min(out.len()), total)
}

pub fn summary(entity: u32) -> Option<SimActorSummary> {
    read_struct(|out| unsafe { import_read_actor_summary(entity as i32, out) })
}

pub fn sheet(entity: u32) -> Option<CombatSheetView> {
    read_struct(|out| unsafe { import_read_combat_sheet(entity as i32, out) })
}

pub fn has_feat(entity: u32, row: u16) -> bool {
    unsafe { import_has_feat(entity as i32, i32::from(row)) == 1 }
}

pub fn has_power(entity: u32, row: u16) -> bool {
    unsafe { import_has_power(entity as i32, i32::from(row)) == 1 }
}

/// The first usable item of `kind` (`consumable_kind`) that `entity` carries.
/// Kept only for legacy item id `0` (version 1 save rows and old payloads).
pub fn first_consumable(entity: u32, kind: u8) -> Option<ConsumableEntry> {
    let mut items = [ConsumableEntry::default(); 4];
    let n = unsafe {
        import_query_inventory_consumables(
            entity as i32,
            i32::from(kind),
            items.as_mut_ptr(),
            items.len() as i32,
        )
    };
    (n > 0).then_some(items[0])
}

/// Finds the exact item `item_id` of `kind` (`consumable_kind`) that `entity`
/// carries, or falls back to [`first_consumable`] when `item_id == 0`.
pub fn find_consumable(entity: u32, kind: u8, item_id: u32) -> Option<ConsumableEntry> {
    if item_id == 0 {
        return first_consumable(entity, kind);
    }
    let mut items = [ConsumableEntry::default(); 64];
    let n = unsafe {
        import_query_inventory_consumables(
            entity as i32,
            i32::from(kind),
            items.as_mut_ptr(),
            items.len() as i32,
        )
    };
    let count = n.clamp(0, items.len() as i32) as usize;
    items[..count]
        .iter()
        .copied()
        .find(|entry| entry.item_id == item_id && entry.stack_count > 0)
}

/// How `b` stands to `a` (`relation`), or a negative error code.
pub fn relation(a: u32, b: u32) -> i32 {
    unsafe { import_check_relation(a as i32, b as i32) }
}

pub fn los(a: u32, b: u32) -> bool {
    unsafe { import_has_los(a as i32, b as i32) == 1 }
}

/// Whether `observer` sees `other` now. A host that cannot tell counts
/// `other` as seen.
pub fn seen(observer: u32, other: u32) -> bool {
    unsafe { import_has_seen(observer as i32, other as i32) != 0 }
}

/// The distance between two characters in whole centimetres, or `None` when
/// either is missing. The host's answer is the same on every machine, and
/// the module compares only the whole centimetres.
pub fn distance_cm(a: u32, b: u32) -> Option<i32> {
    let metres = unsafe { import_distance_m(a as i32, b as i32) };
    (metres.is_finite() && metres >= 0.0)
        .then_some((metres * 100.0).clamp(0.0, 2_000_000_000.0) as i32)
}

/// Queries the paired combat animation rows for an exchange.
/// `answer`: `0 = Parry`, `1 = Dodge`, `2 = Damage`.
pub fn round_anim(
    attacker: u32,
    target: u32,
    feat: u16,
    answer: u8,
    seed: u8,
) -> Option<RoundAnimResult> {
    read_struct(|out| unsafe {
        import_query_round_anim(
            attacker as i32,
            target as i32,
            i32::from(feat),
            i32::from(answer),
            i32::from(seed),
            out,
        )
    })
}

pub fn script_head(entity: u32) -> Option<ScriptQueueHead> {
    read_struct(|out| unsafe { import_read_script_queue_head(entity as i32, out) })
}

/// Reads the component `comp` of `entity` into `out` and returns its length,
/// or 0 when the character has no row.
pub fn read_component(entity: u32, comp: u16, out: &mut [u8]) -> usize {
    let n = unsafe {
        import_read_component(
            entity as i32,
            i32::from(comp),
            out.as_mut_ptr(),
            out.len() as i32,
        )
    };
    n.clamp(0, out.len() as i32) as usize
}

pub fn write_component(entity: u32, comp: u16, bytes: &[u8]) -> i32 {
    unsafe {
        import_write_component(
            entity as i32,
            i32::from(comp),
            bytes.as_ptr(),
            bytes.len() as i32,
        )
    }
}

/// Removes the component `comp` from `entity`. A negative length removes
/// the row.
pub fn remove_component(entity: u32, comp: u16) -> i32 {
    unsafe { import_write_component(entity as i32, i32::from(comp), core::ptr::null(), -1) }
}

pub fn rng() -> u32 {
    unsafe { import_rng_next_u32() as u32 }
}

/// A die of `sides` sides, from 1 to `sides`. A die of 0 sides rolls 0.
pub fn roll(sides: u32) -> u32 {
    if sides == 0 { 0 } else { rng() % sides + 1 }
}

/// `count` dice of `sides` sides added together.
pub fn roll_dice(count: u32, sides: u32) -> i32 {
    (0..count).map(|_| roll(sides) as i32).sum()
}

fn setting(key: &str, text: &mut [u8]) -> Option<(ModSettingHeader, usize)> {
    let mut buf = [0u8; 48];
    let n = unsafe {
        import_read_mod_setting(
            key.as_ptr(),
            key.len() as i32,
            buf.as_mut_ptr(),
            buf.len() as i32,
        )
    };
    let header_len = size_of::<ModSettingHeader>();
    if n < header_len as i32 {
        return None;
    }
    let header = unsafe { buf.as_ptr().cast::<ModSettingHeader>().read_unaligned() };
    let len = (n as usize - header_len).min(text.len());
    text[..len].copy_from_slice(&buf[header_len..header_len + len]);
    Some((header, len))
}

/// A `bool` setting of the mod, or `default` when the profile has none.
pub fn setting_bool(key: &str, default: bool) -> bool {
    match setting(key, &mut []) {
        Some((header, _)) if header.kind == mod_setting_kind::BOOL => header.int_or_bits != 0,
        _ => default,
    }
}

/// Whether the `choice` setting `key` reads `value`.
pub fn setting_is(key: &str, value: &str) -> bool {
    let mut text = [0u8; 32];
    match setting(key, &mut text) {
        Some((_, len)) => &text[..len] == value.as_bytes(),
        None => false,
    }
}

/// An `int` or integer-valued `choice` setting of the mod, or `default`.
pub fn setting_int(key: &str, default: i32) -> i32 {
    let mut text = [0u8; 32];
    match setting(key, &mut text) {
        Some((header, _)) if header.kind == mod_setting_kind::INT => header.int_or_bits,
        Some((header, len))
            if matches!(
                header.kind,
                mod_setting_kind::CHOICE | mod_setting_kind::STRING
            ) =>
        {
            core::str::from_utf8(&text[..len])
                .ok()
                .and_then(|s| s.trim().parse::<i32>().ok())
                .unwrap_or(default)
        }
        _ => default,
    }
}

/// Emits one `SimCmd` and returns the host's status: 0, or a negative
/// `SIM_ERR_*` code.
pub fn emit<T>(cmd: &T) -> i32 {
    unsafe { import_emit_sim_cmd((cmd as *const T).cast(), size_of::<T>() as i32) }
}
