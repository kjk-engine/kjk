#![no_std]

use core::panic::PanicInfo;
use kjk_abi::{
    BleedEntry, DT_MS, DamageEvent, HOOK_AFTER_DAMAGE, HOOK_BEFORE_DAMAGE, HookDesc,
    PowerEffectDesc, SECTION_BLEED_STATUS, TYPE_BLUDGEONING,
};

const MAX_BLEED: usize = 256;
const MAX_EVENTS: usize = 512;
const MOD_ID_HASH: u32 = 0xB1EE_D001;

static mut BLEED_BUF: [BleedEntry; MAX_BLEED] = [zeroed_bleed(); MAX_BLEED];
static mut EVENTS_BUF: [DamageEvent; MAX_EVENTS] = [zeroed_event(); MAX_EVENTS];
static mut DOT_EVENTS_BUF: [DamageEvent; MAX_EVENTS] = [zeroed_event(); MAX_EVENTS];

const fn zeroed_bleed() -> BleedEntry {
    BleedEntry {
        actor_id: 0,
        source_id: 0,
        remaining_ms: 0,
        tick_accum_ms: 0,
        stacks: 0,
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
pub extern "C" fn bleed_ptr() -> *mut BleedEntry {
    core::ptr::addr_of_mut!(BLEED_BUF) as *mut BleedEntry
}

#[unsafe(no_mangle)]
pub extern "C" fn events_ptr() -> *mut DamageEvent {
    core::ptr::addr_of_mut!(EVENTS_BUF) as *mut DamageEvent
}

#[unsafe(no_mangle)]
pub extern "C" fn dot_events_ptr() -> *const DamageEvent {
    core::ptr::addr_of!(DOT_EVENTS_BUF) as *const DamageEvent
}

#[unsafe(no_mangle)]
pub extern "C" fn mod_register_powers(_out_ptr: *mut PowerEffectDesc, _max_len: u32) -> u32 {
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn mod_register_hooks(out_ptr: *mut HookDesc, max_len: u32) -> u32 {
    if max_len < 2 || out_ptr.is_null() {
        return 0;
    }
    unsafe {
        *out_ptr.add(0) = HookDesc {
            mod_id_hash: MOD_ID_HASH,
            hook_stage: HOOK_BEFORE_DAMAGE,
            _pad0: 0,
            priority: 10,
            component_kind: SECTION_BLEED_STATUS,
            _pad1: 0,
        };
        *out_ptr.add(1) = HookDesc {
            mod_id_hash: MOD_ID_HASH,
            hook_stage: HOOK_AFTER_DAMAGE,
            _pad0: 0,
            priority: 20,
            component_kind: SECTION_BLEED_STATUS,
            _pad1: 0,
        };
    }
    2
}

/// `OnBeforeDamage` hook: amplifies incoming Force or physical melee damage by
/// `+15% + 5% * bleed_stacks` on targets already suffering from Sith Bleed.
#[unsafe(no_mangle)]
pub extern "C" fn on_before_damage(event_count: u32, bleed_count: u32) -> u32 {
    let n_events = (event_count as usize).min(MAX_EVENTS);
    let n_bleed = (bleed_count as usize).min(MAX_BLEED);
    let events = unsafe {
        core::slice::from_raw_parts_mut(
            core::ptr::addr_of_mut!(EVENTS_BUF) as *mut DamageEvent,
            n_events,
        )
    };
    let bleed = unsafe {
        core::slice::from_raw_parts(core::ptr::addr_of!(BLEED_BUF) as *const BleedEntry, n_bleed)
    };

    for ev in events.iter_mut() {
        if ev.cancelled != 0 || ev.final_centi <= 0 {
            continue;
        }
        if ev.is_force == 0 && ev.damage_type > 2 {
            continue;
        }
        if let Ok(idx) = bleed.binary_search_by_key(&ev.target_id, |b| b.actor_id) {
            let stacks = i64::from(bleed[idx].stacks.min(4));
            if stacks > 0 {
                let mult = 115 + 5 * stacks;
                ev.final_centi = i32::try_from(i64::from(ev.final_centi) * mult / 100)
                    .unwrap_or(i32::MAX);
            }
        }
    }
    n_events as u32
}

/// `OnAfterDamage` hook: applies/refreshes stacking bleed on Force/melee hits and
/// advances bleeding DoT timers. Returns `(new_bleed_count as u64) | ((dot_events as u64) << 32)`.
#[unsafe(no_mangle)]
pub extern "C" fn on_after_damage(
    event_count: u32,
    bleed_count: u32,
    perturb_flag: u32,
) -> u64 {
    let n_events = (event_count as usize).min(MAX_EVENTS);
    let mut n_bleed = (bleed_count as usize).min(MAX_BLEED);
    let events = unsafe {
        core::slice::from_raw_parts(
            core::ptr::addr_of!(EVENTS_BUF) as *const DamageEvent,
            n_events,
        )
    };
    let bleed = unsafe {
        core::slice::from_raw_parts_mut(
            core::ptr::addr_of_mut!(BLEED_BUF) as *mut BleedEntry,
            MAX_BLEED,
        )
    };
    let dot_events = unsafe {
        core::slice::from_raw_parts_mut(
            core::ptr::addr_of_mut!(DOT_EVENTS_BUF) as *mut DamageEvent,
            MAX_EVENTS,
        )
    };

    // 1. Apply/refresh BleedStatus on landed Force or physical melee hits.
    for ev in events.iter() {
        if ev.cancelled != 0 || ev.final_centi <= 0 {
            continue;
        }
        if ev.is_force == 0 && ev.damage_type > 2 {
            continue;
        }
        match bleed[..n_bleed].binary_search_by_key(&ev.target_id, |b| b.actor_id) {
            Ok(idx) => {
                bleed[idx].stacks = (bleed[idx].stacks + 1).min(4);
                bleed[idx].remaining_ms = 3200;
                bleed[idx].source_id = ev.attacker_id;
            }
            Err(pos) if n_bleed < MAX_BLEED => {
                for k in (pos..n_bleed).rev() {
                    bleed[k + 1] = bleed[k];
                }
                bleed[pos] = BleedEntry {
                    actor_id: ev.target_id,
                    source_id: ev.attacker_id,
                    remaining_ms: 3200,
                    tick_accum_ms: 0,
                    stacks: 1,
                    _pad: [0; 3],
                };
                n_bleed += 1;
            }
            _ => {}
        }
    }

    // Optional desync perturbation for attribution verification only.
    if perturb_flag != 0 && n_bleed > 0 {
        bleed[0].stacks = bleed[0].stacks.saturating_add(1);
        bleed[0].remaining_ms = bleed[0].remaining_ms.saturating_add(120);
    }

    // 2. Tick active BleedStatus entries and emit DoT damage events.
    let mut emitted = 0usize;
    let mut write_idx = 0usize;
    for idx in 0..n_bleed {
        let mut entry = bleed[idx];
        let step_ms = DT_MS as u32;
        entry.remaining_ms = entry.remaining_ms.saturating_sub(step_ms);
        entry.tick_accum_ms += step_ms;
        if entry.tick_accum_ms >= 500 {
            entry.tick_accum_ms -= 500;
            if emitted < MAX_EVENTS {
                let raw = 180 * i32::from(entry.stacks);
                dot_events[emitted] = DamageEvent {
                    attacker_id: entry.source_id,
                    target_id: entry.actor_id,
                    raw_centi: raw,
                    final_centi: raw,
                    damage_type: TYPE_BLUDGEONING,
                    is_force: 0,
                    bypass_guards: 1,
                    cancelled: 0,
                };
                emitted += 1;
            }
        }
        if entry.remaining_ms > 0 {
            bleed[write_idx] = entry;
            write_idx += 1;
        }
    }

    (write_idx as u64) | ((emitted as u64) << 32)
}
