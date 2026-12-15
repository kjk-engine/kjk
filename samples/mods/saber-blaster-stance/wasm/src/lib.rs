#![no_std]

use core::panic::PanicInfo;

use mod_abi::{
    DeliveryKind, SourceKind, component_tick_call, damage_call, read_u16_le, read_u32_le,
    write_u16_le, write_u32_le,
};

mod_abi::export_io_buffer!();

#[panic_handler]
fn panic(_: &PanicInfo) -> ! {
    core::arch::wasm32::unreachable()
}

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
pub extern "C" fn init_post_load() {}

fn decode_weave(bytes: &[u8]) -> (u8, u16, u32, u32) {
    if bytes.len() < 12 {
        return (WEAVE_NONE, 0, 0, 0);
    }
    (
        bytes[0],
        read_u16_le(bytes, 2).unwrap_or(0),
        read_u32_le(bytes, 4).unwrap_or(0),
        read_u32_le(bytes, 8).unwrap_or(0),
    )
}

fn encode_weave(state: u8, combo: u16, expires_ms: u32, attacker_id: u32) -> [u8; 12] {
    let mut out = [0u8; 12];
    out[0] = state;
    write_u16_le(&mut out, 2, combo);
    write_u32_le(&mut out, 4, expires_ms);
    write_u32_le(&mut out, 8, attacker_id);
    out
}

#[unsafe(no_mangle)]
pub extern "C" fn kjk_on_damage(
    input: *const u8,
    input_len: u32,
    output: *mut u8,
    output_len: u32,
) -> i32 {
    let Some(mut call) = (unsafe { damage_call(input, input_len, output, output_len) }) else {
        return 1;
    };
    let ctx = *call.ctx();
    if ctx.source != SourceKind::Weapon {
        return call.finish();
    }

    let now_lo = ctx.now_ms as u32;
    let (mut state, mut combo, expires_ms, prev_attacker) = call
        .comp(ctx.target, COMP_WEAVE)
        .map_or((WEAVE_NONE, 0, 0, 0), decode_weave);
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
                call.out_mut().scale_percent(SABER_WEAVE_PERCENT);
                combo = combo.saturating_add(1);
                (WEAVE_SABER_PRIMED, Some(NOTICE_SABER_PROC))
            } else {
                combo = combo.max(1);
                (WEAVE_SABER_PRIMED, None)
            }
        }
        DeliveryKind::Blaster => {
            if state == WEAVE_SABER_PRIMED {
                call.out_mut().scale_percent(BLASTER_WEAVE_PERCENT);
                combo = combo.saturating_add(1);
                (WEAVE_BLASTER_PRIMED, Some(NOTICE_BLASTER_PROC))
            } else {
                combo = combo.max(1);
                (WEAVE_BLASTER_PRIMED, None)
            }
        }
        _ => return call.finish(),
    };

    let payload = encode_weave(
        next_state,
        combo,
        now_lo.wrapping_add(WEAVE_WINDOW_MS),
        ctx.attacker,
    );
    let mut trailer = call.finish_with_trailer();
    if trailer.set_comp(COMP_WEAVE, &payload)
        && let Some(tag) = notice_tag
    {
        let mut notice_payload = [0u8; 8];
        write_u32_le(&mut notice_payload, 0, ctx.target);
        write_u16_le(&mut notice_payload, 4, combo);
        notice_payload[6] = next_state;
        let (_off, mut notices) = trailer.into_notices();
        notices.broadcast(tag, &notice_payload);
    }

    0
}

/// Removes expired `[components.weave]` rows so `all_peers` component tables
/// never accumulate stale entries across long sessions.
#[unsafe(no_mangle)]
pub extern "C" fn kjk_component_tick(
    input: *const u8,
    input_len: u32,
    output: *mut u8,
    output_len: u32,
) -> i32 {
    let Some(mut call) = (unsafe { component_tick_call(input, input_len, output, output_len) })
    else {
        return 0;
    };
    let step = *call.step();
    if step.comp_index != COMP_WEAVE || step.stride < 12 {
        return 0;
    }
    let now_lo = step.now_ms as u32;
    call.for_each_row(|_entity, data, _len, remove, _delta| {
        let (state, _, expires_ms, _) = decode_weave(data);
        if state == WEAVE_NONE || expires_ms.wrapping_sub(now_lo) > WEAVE_WINDOW_MS {
            *remove = true;
        }
    });
    0
}
