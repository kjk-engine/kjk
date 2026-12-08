#![no_std]

use core::mem::size_of;
use core::panic::PanicInfo;

use mod_abi::wasm::{
    ABI_VERSION, IO_BYTES, NOTICE_SEAT_BROADCAST, align4, write_notice_trailer,
};
use mod_abi::{
    COMP_WRITE_SET, CompWriteHeader, DamageCtx, DamageMod, DeliveryKind, SourceKind, damage_comp,
    push_damage_comp_write,
};

#[panic_handler]
fn panic(_: &PanicInfo) -> ! {
    core::arch::wasm32::unreachable()
}

#[repr(align(8))]
#[allow(dead_code)]
struct IoBuf([u8; IO_BYTES]);

static mut IO: IoBuf = IoBuf([0; IO_BYTES]);

/// Component index 0 is `[components.weave]` (8 bytes, AllPeers).
/// Layout: `[state: u8, pad: u8, combo: u16, expires_ms: u32]`
/// - `state == 1`: Saber-primed -> next blaster hit deals +35% damage.
/// - `state == 2`: Blaster-primed -> next saber hit deals +30% damage.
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

fn decode_weave(bytes: &[u8]) -> (u8, u16, u32) {
    if bytes.len() < 8 {
        return (WEAVE_NONE, 0, 0);
    }
    let state = bytes[0];
    let combo = u16::from_le_bytes([bytes[2], bytes[3]]);
    let expires = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
    (state, combo, expires)
}

fn encode_weave(state: u8, combo: u16, expires_ms: u32) -> [u8; 8] {
    let c = combo.to_le_bytes();
    let e = expires_ms.to_le_bytes();
    [state, 0, c[0], c[1], e[0], e[1], e[2], e[3]]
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
    let (mut state, mut combo, expires_ms) = existing.map_or((WEAVE_NONE, 0, 0), decode_weave);
    // Expire stale primes outside the 4-second weave window.
    if state != WEAVE_NONE && expires_ms.wrapping_sub(now_lo) > WEAVE_WINDOW_MS {
        state = WEAVE_NONE;
        combo = 0;
    }

    let (next_state, notice_tag) = match ctx.delivery {
        DeliveryKind::Lightsaber => {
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

    let payload = encode_weave(next_state, combo, now_lo.wrapping_add(WEAVE_WINDOW_MS));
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
