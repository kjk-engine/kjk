#![no_std]

use core::panic::PanicInfo;
use kjk_abi::{
    ActorCombat, CrushedEntry, DT_MS, DamageEvent, FLAG_PLOT, HookDesc, PowerEffectDesc,
    SECTION_CRUSHED_STATUS, TYPE_BLUDGEONING, UNIT,
};

const MAX_ACTORS: usize = 256;
const MAX_CRUSHED: usize = 256;
const MAX_EVENTS: usize = 512;

static mut ACTORS_BUF: [ActorCombat; MAX_ACTORS] = [zeroed_actor(); MAX_ACTORS];
static mut CRUSHED_BUF: [CrushedEntry; MAX_CRUSHED] = [zeroed_crushed(); MAX_CRUSHED];
static mut EVENTS_BUF: [DamageEvent; MAX_EVENTS] = [zeroed_event(); MAX_EVENTS];

const fn zeroed_actor() -> ActorCombat {
    ActorCombat {
        id: 0,
        target_idx: 0,
        x: 0.0,
        y: 0.0,
        vx: 0.0,
        vy: 0.0,
        yaw_deg: 0.0,
        move_scale: 1.0,
        hp: 0,
        fp: 0,
        max_hp: 0,
        effective_max_hp: 0,
        party: 0,
        race: 0,
        level: 0,
        flags: 0,
        base_abilities: [10; 6],
        base_saves: [0; 3],
        base_defence: 0,
        base_attack: 0,
        bab: 0,
        force_focus_tier: 0,
        guards_immunity: [0; 13],
        guards_resist: [0; 13],
        speed_level: 0,
        protect_level: 0,
        absorb_level: 0,
        valor_level: 0,
        resist_level: 0,
        slow_level: 0,
        sapped_lost: 0,
        poison_immune: 0,
        whirlwind_active: 0,
        weapon_dice: 0,
        weapon_die: 0,
        weapon_bonus: 0,
        weapon_crit_mult: 1,
        weapon_damage_types: 0,
        weapon_cadence_ms: 1000,
        speed_until: 0,
        protect_until: 0,
        absorb_until: 0,
        valor_until: 0,
        resist_until: 0,
        slow_until: 0,
        sapped_next_ms: 0,
        held_until: 0,
        attack_cd_ms: 0,
        effective_defence: 0,
        effective_attack: 0,
        effective_saves: [0; 3],
        effective_extra_attacks: 0,
        last_damage_centi: 0,
        last_damage_type: 0,
        _pad: [0; 5],
    }
}

const fn zeroed_crushed() -> CrushedEntry {
    CrushedEntry {
        actor_id: 0,
        caster_id: 0,
        remaining_ms: 0,
        tick_accum_ms: 0,
        severity: 0,
        _pad: [0; 3],
    }
}

const fn zeroed_event() -> DamageEvent {
    DamageEvent {
        attacker_id: 0,
        target_id: 0,
        raw_centi: 0,
        final_centi: 0,
        damage_type: 0,
        is_force: 0,
        bypass_guards: 0,
        cancelled: 0,
    }
}

#[panic_handler]
fn panic(_info: &PanicInfo) -> ! {
    loop {}
}

#[unsafe(no_mangle)]
pub extern "C" fn actors_ptr() -> *mut ActorCombat {
    core::ptr::addr_of_mut!(ACTORS_BUF) as *mut ActorCombat
}

#[unsafe(no_mangle)]
pub extern "C" fn crushed_ptr() -> *mut CrushedEntry {
    core::ptr::addr_of_mut!(CRUSHED_BUF) as *mut CrushedEntry
}

#[unsafe(no_mangle)]
pub extern "C" fn events_ptr() -> *const DamageEvent {
    core::ptr::addr_of!(EVENTS_BUF) as *const DamageEvent
}

#[unsafe(no_mangle)]
pub extern "C" fn mod_register_powers(out_ptr: *mut PowerEffectDesc, max_len: u32) -> u32 {
    if max_len == 0 || out_ptr.is_null() {
        return 0;
    }
    unsafe {
        *out_ptr = PowerEffectDesc {
            power_id: 0x4B4A_0001,
            spell_row: 197, // Force Crush
            component_kind: SECTION_CRUSHED_STATUS,
            fp_cost_centi: 2500,
            cooldown_ms: 4000,
            range_units: 12.0 / UNIT,
            save_dc_bonus: 2,
            _pad: [0; 3],
        };
    }
    1
}

#[unsafe(no_mangle)]
pub extern "C" fn mod_register_hooks(_out_ptr: *mut HookDesc, _max_len: u32) -> u32 {
    0
}

/// Evaluates Force Crush casts and advances host-owned `CrushedStatus` sparse component entries.
/// Returns `(new_crushed_count as u64) | ((emitted_events as u64) << 32)`.
#[unsafe(no_mangle)]
pub extern "C" fn step_force_crush(
    actor_count: u32,
    crushed_count: u32,
    _now_ms: u64,
    tick: u32,
) -> u64 {
    let n_actors = (actor_count as usize).min(MAX_ACTORS);
    let mut n_crushed = (crushed_count as usize).min(MAX_CRUSHED);
    let actors = unsafe {
        core::slice::from_raw_parts_mut(
            core::ptr::addr_of_mut!(ACTORS_BUF) as *mut ActorCombat,
            n_actors,
        )
    };
    let crushed = unsafe {
        core::slice::from_raw_parts_mut(
            core::ptr::addr_of_mut!(CRUSHED_BUF) as *mut CrushedEntry,
            MAX_CRUSHED,
        )
    };
    let events = unsafe {
        core::slice::from_raw_parts_mut(
            core::ptr::addr_of_mut!(EVENTS_BUF) as *mut DamageEvent,
            MAX_EVENTS,
        )
    };

    let range_sq = (12.0 / UNIT) * (12.0 / UNIT);

    // 1. Cast Force Crush deterministically for Force users on cooldown cadence.
    for i in 0..n_actors {
        if (i % 4) != 0 || actors[i].hp <= 0 || actors[i].fp < 2500 {
            continue;
        }
        if (tick % 100) != ((i as u32 * 13) % 100) {
            continue;
        }
        let tgt_idx = (actors[i].target_idx as usize) % n_actors;
        if tgt_idx == i || actors[tgt_idx].hp <= 0 || (actors[tgt_idx].flags & FLAG_PLOT != 0) {
            continue;
        }
        let dx = actors[tgt_idx].x - actors[i].x;
        let dy = actors[tgt_idx].y - actors[i].y;
        if dx * dx + dy * dy > range_sq {
            continue;
        }
        actors[i].fp -= 2500;
        let target_id = actors[tgt_idx].id;
        let caster_id = actors[i].id;
        let severity = (1 + actors[i].level / 6).clamp(1, 5);

        if let Some(slot) = crushed[..n_crushed].iter_mut().find(|c| c.actor_id == target_id) {
            slot.caster_id = caster_id;
            slot.remaining_ms = 2400;
            slot.severity = slot.severity.max(severity);
        } else if n_crushed < MAX_CRUSHED {
            // Insert keeping ascending actor_id order for deterministic sparse hashing.
            let pos = crushed[..n_crushed]
                .binary_search_by_key(&target_id, |c| c.actor_id)
                .unwrap_or_else(|p| p);
            for k in (pos..n_crushed).rev() {
                crushed[k + 1] = crushed[k];
            }
            crushed[pos] = CrushedEntry {
                actor_id: target_id,
                caster_id,
                remaining_ms: 2400,
                tick_accum_ms: 0,
                severity,
                _pad: [0; 3],
            };
            n_crushed += 1;
        }
    }

    // 2. Tick active CrushedStatus entries and emit armor-piercing physical Force damage.
    let mut emitted = 0usize;
    let mut write_idx = 0usize;
    for idx in 0..n_crushed {
        let mut entry = crushed[idx];
        let step_ms = DT_MS as u32;
        entry.remaining_ms = entry.remaining_ms.saturating_sub(step_ms);
        entry.tick_accum_ms += step_ms;
        if entry.tick_accum_ms >= 400 {
            entry.tick_accum_ms -= 400;
            if emitted < MAX_EVENTS {
                let raw = 450 * i32::from(entry.severity);
                events[emitted] = DamageEvent {
                    attacker_id: entry.caster_id,
                    target_id: entry.actor_id,
                    raw_centi: raw,
                    final_centi: raw,
                    damage_type: TYPE_BLUDGEONING,
                    is_force: 1,
                    bypass_guards: 1,
                    cancelled: 0,
                };
                emitted += 1;
            }
        }
        if entry.remaining_ms > 0 {
            crushed[write_idx] = entry;
            write_idx += 1;
        }
    }

    (write_idx as u64) | ((emitted as u64) << 32)
}
