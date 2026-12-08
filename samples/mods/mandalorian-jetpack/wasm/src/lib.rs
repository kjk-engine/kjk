#![no_std]

use core::panic::PanicInfo;

use mod_abi::wasm::{NOTICE_SEAT_BROADCAST, write_notice_trailer};
use mod_abi::{
    COMP_WRITE_SET, MotionCtx, MotionOut, motion_comp, motion_out_flags,
    push_motion_comp_write_end, read_u32_le, write_u32_le,
};

mod_abi::export_io_buffer!();

#[panic_handler]
fn panic(_: &PanicInfo) -> ! {
    core::arch::wasm32::unreachable()
}

/// Anim::BOTH_INAIR1 index (append-only Anim enum index 14).
const ANIM_BOTH_INAIR1: u16 = 14;

/// State bit flags stored in the 8-byte piecewise-linear `jetpack` component:
/// bytes 0..2: fuel_permille (0..=1000) at `changed_ms`
/// bytes 2..4: state_bits
/// bytes 4..8: changed_ms (u32, low 32 bits of sim now_ms)
const STATE_THRUST: u16 = 1 << 0;
const STATE_HOVER: u16 = 1 << 1;
const STATE_HOVER_KEY_HELD: u16 = 1 << 2;
const STATE_OVERHEATED: u16 = 1 << 3;
const STATE_RECHARGING: u16 = 1 << 4;

/// Fuel rates in permille per second (1000 = 100%).
const BURN_THRUST_PER_SEC: u32 = 250; // 4.0 s full climb burn
const BURN_HOVER_PER_SEC: u32 = 120; // 8.3 s hover
const RECHARGE_PER_SEC: u32 = 220; // ~4.5 s full recharge on ground
const OVERHEAT_CLEAR_PERMILLE: u16 = 350;

/// Flight physics tuning (JA units; velocity rounds at 125 Hz so thrust >> 62 u/s^2).
const CLIMB_ACCEL_Z: f32 = 1050.0;
const MAX_CLIMB_VZ: f32 = 340.0;
const HOVER_DAMP_ACCEL_Z: f32 = 900.0;
const CUSHION_ACCEL_Z: f32 = 1200.0;

const NOTICE_IGNITE: u16 = 1;
const NOTICE_SHUTDOWN: u16 = 2;
const NOTICE_FLAMEOUT: u16 = 3;

#[unsafe(no_mangle)]
pub extern "C" fn init_post_load() {}

fn eval_fuel(base_fuel: u16, state: u16, changed_ms: u32, now_ms: u32) -> u16 {
    let dt_ms = now_ms.wrapping_sub(changed_ms);
    if state & STATE_THRUST != 0 {
        let burned = ((u64::from(dt_ms) * u64::from(BURN_THRUST_PER_SEC)) / 1000) as u32;
        base_fuel.saturating_sub(burned.min(1000) as u16)
    } else if state & STATE_HOVER != 0 && state & STATE_RECHARGING == 0 {
        let burned = ((u64::from(dt_ms) * u64::from(BURN_HOVER_PER_SEC)) / 1000) as u32;
        base_fuel.saturating_sub(burned.min(1000) as u16)
    } else if state & STATE_RECHARGING != 0 {
        let gained = ((u64::from(dt_ms) * u64::from(RECHARGE_PER_SEC)) / 1000) as u32;
        base_fuel.saturating_add(gained.min(1000) as u16).min(1000)
    } else {
        base_fuel
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn kjk_move_tick(
    input: *const u8,
    input_len: u32,
    output: *mut u8,
    output_len: u32,
) -> i32 {
    if (input_len as usize) < core::mem::size_of::<MotionCtx>()
        || (output_len as usize) < core::mem::size_of::<MotionOut>()
    {
        return 1;
    }
    let ctx = unsafe { input.cast::<MotionCtx>().read_unaligned() };
    // Require FEAT_JETPACK (row 0 of [wasm].rows).
    if ctx.feat_mask & 1 == 0 {
        return 0;
    }

    let now32 = ctx.now_ms as u32;
    let (base_fuel, prev_state, changed_ms, had_row) =
        match unsafe { motion_comp(input, input_len, ctx.entity, 0) } {
            Some(row) if row.len() >= 8 => {
                let fuel = u16::from_le_bytes([row[0], row[1]]).min(1000);
                let state = u16::from_le_bytes([row[2], row[3]]);
                let ts = read_u32_le(row, 4).unwrap_or(now32);
                (fuel, state, ts, true)
            }
            _ => (1000u16, 0u16, now32, false),
        };

    let fuel = eval_fuel(base_fuel, prev_state, changed_ms, now32);
    let mut state = prev_state;
    let mut notice_tag: u16 = 0;

    // Edge-detect hover toggle on held input bit 1 (zero round-trip lag).
    let hover_key = (ctx.mod_inputs & 2) != 0;
    if hover_key && (state & STATE_HOVER_KEY_HELD == 0) {
        state ^= STATE_HOVER;
    }
    if hover_key {
        state |= STATE_HOVER_KEY_HELD;
    } else {
        state &= !STATE_HOVER_KEY_HELD;
    }

    // Clear overheat once fuel recovers above threshold.
    if (state & STATE_OVERHEATED != 0) && fuel >= OVERHEAT_CLEAR_PERMILLE {
        state &= !STATE_OVERHEATED;
    }

    let thrust_key = (ctx.mod_inputs & 1) != 0;
    let midair_jump = ctx.grounded == 0 && ctx.up >= 10 && ctx.velocity[2] <= 180.0;
    let incapacitated = ctx.cc_flags != 0;
    let wants_thrust = !incapacitated && (thrust_key || midair_jump);
    let can_burn = !incapacitated && (state & STATE_OVERHEATED == 0) && fuel > 0;

    let thrusting = wants_thrust && can_burn;
    let hovering = !thrusting && (state & STATE_HOVER != 0) && ctx.grounded == 0 && can_burn;

    if thrusting {
        state |= STATE_THRUST;
        state &= !STATE_RECHARGING;
        if prev_state & STATE_THRUST == 0 {
            notice_tag = NOTICE_IGNITE;
        }
    } else {
        if prev_state & STATE_THRUST != 0 {
            notice_tag = if fuel == 0 {
                NOTICE_FLAMEOUT
            } else {
                NOTICE_SHUTDOWN
            };
        }
        state &= !STATE_THRUST;
        if hovering {
            state &= !STATE_RECHARGING;
        } else if ctx.grounded != 0 && fuel < 1000 {
            state |= STATE_RECHARGING;
        } else {
            state &= !STATE_RECHARGING;
        }
    }

    if fuel == 0 && (wants_thrust || hovering) {
        state |= STATE_OVERHEATED;
        state &= !(STATE_THRUST | STATE_HOVER);
        notice_tag = NOTICE_FLAMEOUT;
    }

    let mut out = unsafe { output.cast::<MotionOut>().read_unaligned() };
    if thrusting {
        out.flags |= motion_out_flags::LEAVE_GROUND
            | motion_out_flags::SUPPRESS_FORCE_JUMP
            | motion_out_flags::SUPPRESS_FALL_HOLD
            | motion_out_flags::SUPPRESS_FALL_EVENT
            | motion_out_flags::SET_LEGS_ANIM;
        out.legs_anim = ANIM_BOTH_INAIR1;
        out.gravity_permille = 0;
        out.air_accel_permille = 5500;
        out.max_speed_permille = 1350;
        if ctx.velocity[2] < MAX_CLIMB_VZ {
            let boost = if ctx.velocity[2] < -120.0 {
                CUSHION_ACCEL_Z
            } else {
                CLIMB_ACCEL_Z
            };
            out.accel[2] = boost;
        }
    } else if hovering {
        out.flags |= motion_out_flags::SUPPRESS_FORCE_JUMP
            | motion_out_flags::SUPPRESS_FALL_HOLD
            | motion_out_flags::SUPPRESS_FALL_EVENT
            | motion_out_flags::SET_LEGS_ANIM;
        out.legs_anim = ANIM_BOTH_INAIR1;
        // Hover via gravity scaling rather than sub-62 u/s^2 thrust so 125 Hz
        // velocity rounding does not zero out gentle lift.
        out.gravity_permille = 40;
        out.air_accel_permille = 6000;
        out.max_speed_permille = 1200;
        if ctx.velocity[2] < -40.0 {
            out.accel[2] = HOVER_DAMP_ACCEL_Z;
        } else if ctx.velocity[2] > 60.0 {
            out.accel[2] = -HOVER_DAMP_ACCEL_Z;
        }
    } else if ctx.grounded == 0 && (state & STATE_OVERHEATED == 0) && fuel > 0 {
        // Always suppress Force Jump conflict when holding explicit thruster key.
        if thrust_key {
            out.flags |= motion_out_flags::SUPPRESS_FORCE_JUMP;
        }
    }

    unsafe {
        output.cast::<MotionOut>().write_unaligned(out);
    }

    // Write the 8-byte component ONLY on state transitions or fuel hitting bounds
    // so steady-state flight/recharge produces ~1 byte/snapshot wire deltas.
    let hit_bounds = ((prev_state & (STATE_THRUST | STATE_HOVER)) != 0 && fuel == 0)
        || ((prev_state & STATE_RECHARGING) != 0 && fuel == 1000);
    let state_changed = !had_row || state != prev_state || hit_bounds;
    let mut trailer_off = core::mem::size_of::<MotionOut>();
    if state_changed {
        if fuel == 1000 {
            state &= !STATE_RECHARGING;
        }
        let mut row = [0u8; 8];
        row[0..2].copy_from_slice(&fuel.to_le_bytes());
        row[2..4].copy_from_slice(&state.to_le_bytes());
        write_u32_le(&mut row, 4, now32);
        if let Some(end) =
            unsafe { push_motion_comp_write_end(output, output_len, 0, COMP_WRITE_SET, &row) }
        {
            trailer_off = end;
        }
    }

    if notice_tag != 0 && trailer_off < output_len as usize {
        let mut payload = [0u8; 8];
        payload[0..4].copy_from_slice(&ctx.entity.to_le_bytes());
        payload[4..6].copy_from_slice(&fuel.to_le_bytes());
        payload[6..8].copy_from_slice(&state.to_le_bytes());
        let buf = unsafe {
            core::slice::from_raw_parts_mut(
                output.add(trailer_off),
                output_len as usize - trailer_off,
            )
        };
        let _ = write_notice_trailer(buf, &[(NOTICE_SEAT_BROADCAST, notice_tag, &payload)]);
    }

    0
}
