#![no_std]

use core::mem::size_of;
use core::panic::PanicInfo;

use mod_abi::wasm::{
    ABI_VERSION, COMP_FLAG_REMOVE, ComponentRowHeader, ComponentStep, IO_BYTES,
    NOTICE_SEAT_BROADCAST, align4, component_deltas_offset, write_notice_trailer,
};
use mod_abi::{
    COMP_WRITE_SET, CompWriteHeader, DamageCtx, DamageMod, DeliveryKind, SourceKind, StatDelta,
    damage_comp, push_damage_comp_write,
};

#[panic_handler]
fn panic(_: &PanicInfo) -> ! {
    core::arch::wasm32::unreachable()
}

#[repr(align(8))]
#[allow(dead_code)]
struct IoBuf([u8; IO_BYTES]);

static mut IO: IoBuf = IoBuf([0; IO_BYTES]);

/// Component index 0 is `[components.weave]` (12 bytes, AllPeers).
/// Layout: `[state: u8, pad: u8, combo: u16, expires_ms: u32, attacker_id: u32]`
/// - `state == 1`: Saber/melee-primed -> next blaster hit by `attacker_id` deals +35% damage.
/// - `state == 2`: Blaster-primed -> next saber/melee hit by `attacker_id` deals +30% damage.
const COMP_WEAVE: u16 = 0;

const WEAVE_NONE: u8 = 0;
const WEAVE_SABER_PRIMED: u8 = 1;
const WEAVE_BLASTER_PRIMED: u8 = 2;

const WEAVE_WINDOW_MS: u32 = 4000;
const BLASTER_WEAVE_PERCENT: u32 = 135;
const SABER_WEAVE_PERCENT: u32 = 130;

const NOTICE_BLASTER_PROC: u16 = 1;
const NOTICE_SABER_PROC: u16 = 2;

#[unsafe(no_mangle)]
pub extern "C" fn kjk_abi_version() -> u32 {
    ABI_VERSION
}

#[unsafe(no_mangle)]
pub extern "C" fn io_buffer() -> *mut u8 {
    core::ptr::addr_of_mut!(IO).cast::<u8>()
}

#[unsafe(no_mangle)]
pub extern "C" fn init_post_load() {}

fn decode_weave(bytes: &[u8]) -> (u8, u16, u32, u32) {
    if bytes.len() < 12 {
        return (WEAVE_NONE, 0, 0, 0);
    }
    let state = bytes[0];
    let combo = u16::from_le_bytes([bytes[2], bytes[3]]);
    let expires = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
    let attacker = u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]);
    (state, combo, expires, attacker)
}

fn encode_weave(state: u8, combo: u16, expires_ms: u32, attacker_id: u32) -> [u8; 12] {
    let c = combo.to_le_bytes();
    let e = expires_ms.to_le_bytes();
    let a = attacker_id.to_le_bytes();
    [
        state, 0, c[0], c[1], e[0], e[1], e[2], e[3], a[0], a[1], a[2], a[3],
    ]
}

#[unsafe(no_mangle)]
pub extern "C" fn kjk_on_damage(
    input: *const u8,
    input_len: u32,
    output: *mut u8,
    output_len: u32,
) -> i32 {
    if (input_len as usize) < size_of::<DamageCtx>()
        || (output_len as usize) < size_of::<DamageMod>()
    {
        return 1;
    }
    // SAFETY: bounds checked above.
    let ctx = unsafe { input.cast::<DamageCtx>().read_unaligned() };
    let mut out = unsafe { output.cast::<DamageMod>().read_unaligned() };

    if ctx.source != SourceKind::Weapon {
        return 0;
    }

    let now_lo = ctx.now_ms as u32;
    let existing = unsafe { damage_comp(input, input_len, &ctx, ctx.target, COMP_WEAVE) };
    let (mut state, mut combo, expires_ms, prev_attacker) =
        existing.map_or((WEAVE_NONE, 0, 0, 0), decode_weave);
    // Scope weave combos per attacker and expire stale primes outside the 4s window.
    if state != WEAVE_NONE
        && (prev_attacker != ctx.attacker || expires_ms.wrapping_sub(now_lo) > WEAVE_WINDOW_MS)
    {
        state = WEAVE_NONE;
        combo = 0;
    }

    let (next_state, notice_tag) = match ctx.delivery {
        DeliveryKind::Lightsaber | DeliveryKind::Melee => {
            if state == WEAVE_BLASTER_PRIMED {
                out.scale_percent(SABER_WEAVE_PERCENT);
                combo = combo.saturating_add(1);
                (WEAVE_SABER_PRIMED, Some(NOTICE_SABER_PROC))
            } else {
                combo = combo.max(1);
                (WEAVE_SABER_PRIMED, None)
            }
        }
        DeliveryKind::Blaster => {
            if state == WEAVE_SABER_PRIMED {
                out.scale_percent(BLASTER_WEAVE_PERCENT);
                combo = combo.saturating_add(1);
                (WEAVE_BLASTER_PRIMED, Some(NOTICE_BLASTER_PROC))
            } else {
                combo = combo.max(1);
                (WEAVE_BLASTER_PRIMED, None)
            }
        }
        _ => return 0,
    };

    unsafe {
        output.cast::<DamageMod>().write_unaligned(out);
    }

    let payload = encode_weave(
        next_state,
        combo,
        now_lo.wrapping_add(WEAVE_WINDOW_MS),
        ctx.attacker,
    );
    let wrote = unsafe {
        push_damage_comp_write(output, output_len, COMP_WEAVE, COMP_WRITE_SET, &payload)
    };

    if wrote {
        if let Some(tag) = notice_tag {
            let notice_off = size_of::<DamageMod>()
                + 4
                + size_of::<CompWriteHeader>()
                + align4(payload.len());
            if notice_off < output_len as usize {
                let mut notice_payload = [0u8; 8];
                notice_payload[0..4].copy_from_slice(&ctx.target.to_le_bytes());
                notice_payload[4..6].copy_from_slice(&combo.to_le_bytes());
                notice_payload[6] = next_state;
                let tail = unsafe {
                    core::slice::from_raw_parts_mut(
                        output.add(notice_off),
                        output_len as usize - notice_off,
                    )
                };
                write_notice_trailer(tail, &[(NOTICE_SEAT_BROADCAST, tag, &notice_payload)]);
            }
        }
    }

    0
}

/// Removes expired `[components.weave]` rows so `all_peers` component tables
/// never accumulate stale entries across long sessions.
#[unsafe(no_mangle)]
pub extern "C" fn kjk_component_tick(
    input: *const u8,
    _len: u32,
    output: *mut u8,
    output_len: u32,
) -> i32 {
    let step: ComponentStep = unsafe { input.cast::<ComponentStep>().read() };
    if step.comp_index != COMP_WEAVE || step.stride < 12 {
        return 0;
    }
    let count = usize::from(step.count);
    let stride = usize::from(step.stride);
    let hdr_size = size_of::<ComponentRowHeader>();
    let row_slot = hdr_size + stride;
    let deltas_at = component_deltas_offset(count, stride);
    let need = deltas_at + count * size_of::<StatDelta>();
    if need > output_len as usize {
        return 0;
    }
    let now_lo = step.now_ms as u32;
    for i in 0..count {
        let base = i * row_slot;
        let hdr = unsafe { &mut *output.add(base).cast::<ComponentRowHeader>() };
        let data = unsafe { core::slice::from_raw_parts(output.add(base + hdr_size), 12) };
        let (state, _, expires_ms, _) = decode_weave(data);
        if state == WEAVE_NONE || expires_ms.wrapping_sub(now_lo) > WEAVE_WINDOW_MS {
            hdr.flags |= COMP_FLAG_REMOVE;
        }
    }
    0
}
