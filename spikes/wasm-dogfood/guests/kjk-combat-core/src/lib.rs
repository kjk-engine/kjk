#![no_std]

use core::panic::PanicInfo;
use core::sync::atomic::{AtomicU32, Ordering};
use kjk_abi::{ActorCombat, DamageEvent, step_combat_effects_slice};

const MAX_ACTORS: usize = 256;
const MAX_EVENTS: usize = 512;

static mut ACTORS_BUF: [ActorCombat; MAX_ACTORS] = [zeroed_actor(); MAX_ACTORS];
static mut EVENTS_BUF: [DamageEvent; MAX_EVENTS] = [zeroed_event(); MAX_EVENTS];

// Deliberate hidden mutable state used for the negative statelessness test:
// if the host does NOT reset linear memory each tick, these accumulate across
// ticks and across rollback, causing divergence.
static mut HIDDEN_LEAK_ACCUM: u32 = 0;
static HIDDEN_LEAK_ATOMIC: AtomicU32 = AtomicU32::new(0);
// Set once during `init_post_load()` BEFORE the host freezes its post-init
// reset baseline, proving one-time setup survives per-tick memory reset.
static mut POST_INIT_MAGIC: u32 = 0;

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

#[link(wasm_import_module = "env")]
unsafe extern "C" {
    fn host_sin_cos_deg(deg: f32) -> u64;
    fn host_atan2_deg(y: f32, x: f32) -> f32;
}

#[inline(always)]
fn call_sin_cos(deg: f32) -> (f32, f32) {
    let packed = unsafe { host_sin_cos_deg(deg) };
    let sin = f32::from_bits(packed as u32);
    let cos = f32::from_bits((packed >> 32) as u32);
    (sin, cos)
}

#[inline(always)]
fn call_atan2(y: f32, x: f32) -> f32 {
    unsafe { host_atan2_deg(y, x) }
}

#[unsafe(no_mangle)]
pub extern "C" fn actors_ptr() -> *mut ActorCombat {
    core::ptr::addr_of_mut!(ACTORS_BUF) as *mut ActorCombat
}

#[unsafe(no_mangle)]
pub extern "C" fn events_ptr() -> *const DamageEvent {
    core::ptr::addr_of!(EVENTS_BUF) as *const DamageEvent
}

#[unsafe(no_mangle)]
pub extern "C" fn max_actors() -> u32 {
    MAX_ACTORS as u32
}

#[unsafe(no_mangle)]
pub extern "C" fn init_post_load() -> u32 {
    unsafe {
        POST_INIT_MAGIC = 0x4B4A_4B38;
        POST_INIT_MAGIC
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn post_init_magic() -> u32 {
    unsafe { POST_INIT_MAGIC }
}

#[unsafe(no_mangle)]
pub extern "C" fn hidden_leak_value() -> u32 {
    HIDDEN_LEAK_ATOMIC.load(Ordering::Relaxed)
}

#[unsafe(no_mangle)]
pub extern "C" fn step_combat_batch(count: u32, now_ms: u64, tick: u32, leak_mode: u32) -> u32 {
    if unsafe { POST_INIT_MAGIC } != 0x4B4A_4B38 {
        return u32::MAX;
    }
    let n = (count as usize).min(MAX_ACTORS);
    let actors = unsafe {
        core::slice::from_raw_parts_mut(core::ptr::addr_of_mut!(ACTORS_BUF) as *mut ActorCombat, n)
    };
    let events = unsafe {
        core::slice::from_raw_parts_mut(
            core::ptr::addr_of_mut!(EVENTS_BUF) as *mut DamageEvent,
            MAX_EVENTS,
        )
    };

    let emitted = step_combat_effects_slice(actors, now_ms, tick, events, call_sin_cos, call_atan2);

    if leak_mode != 0 {
        let prev_atomic = HIDDEN_LEAK_ATOMIC.fetch_add(1, Ordering::Relaxed);
        let prev_mut = unsafe {
            let v = HIDDEN_LEAK_ACCUM;
            HIDDEN_LEAK_ACCUM = v.wrapping_add(1 + (tick & 3));
            v
        };
        let bias = ((prev_atomic.wrapping_add(prev_mut)) % 97) as i32;
        if bias != 0 {
            for a in actors.iter_mut() {
                a.hp = a.hp.saturating_sub(bias);
            }
        }
    }

    emitted as u32
}
