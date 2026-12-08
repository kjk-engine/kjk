//! Client-side presentation WASM module for `sith-bleed-hud`.
//!
//! Subscribes to `sith-bleed:bleed` (`end_ms: u64`, little-endian), compares
//! against `ViewFrameInfo::view_ms`, drives `mod:sith-bleed-hud:{active, ratio,
//! label, color}`, emits a crimson light pulse and burst on bleeding characters,
//! and plays a spatial pulse audio cue (`audio/pulse.wav`) when a character
//! begins bleeding.

#![no_std]

use mod_abi::read_u64_le;
use mod_abi::view::host;

mod_abi::export_view_mod!();

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    core::arch::wasm32::unreachable()
}

/// Duration of Force Bleed in milliseconds (12 seconds, matching `sith-bleed`).
const BLEED_DURATION_MS: u64 = 12_000;

/// Maximum bleeding entities tracked for new-bleed audio pulse detection.
const MAX_TRACKED: usize = 32;

/// Scratch buffer for packed component batch reads.
const COMP_BUF_LEN: usize = 1024;

static mut PREV_BLEEDING: [u32; MAX_TRACKED] = [0; MAX_TRACKED];
static mut PREV_COUNT: usize = 0;
static mut LAST_PULSE_MS: u64 = 0;
static mut COMP_BUF: [u8; COMP_BUF_LEN] = [0; COMP_BUF_LEN];

#[unsafe(no_mangle)]
pub extern "C" fn kjk_view_init() {
    // SAFETY: single-threaded WASM guest initialization.
    unsafe {
        PREV_COUNT = 0;
        LAST_PULSE_MS = 0;
    }
}

/// Formats `"BLEED X.Ys"` into `dst` without heap allocation or `core::fmt`.
fn format_bleed_label(rem_ms: u64, dst: &mut [u8; 24]) -> &str {
    let prefix = b"BLEED ";
    dst[..prefix.len()].copy_from_slice(prefix);
    let mut pos = prefix.len();

    let tenths_total = (rem_ms + 50) / 100;
    let secs = tenths_total / 10;
    let tenths = (tenths_total % 10) as u8;

    if secs >= 10 {
        let tens = ((secs / 10) % 10) as u8;
        dst[pos] = b'0' + tens;
        pos += 1;
    }
    dst[pos] = b'0' + (secs % 10) as u8;
    pos += 1;
    dst[pos] = b'.';
    pos += 1;
    dst[pos] = b'0' + tenths;
    pos += 1;
    dst[pos] = b's';
    pos += 1;
    core::str::from_utf8(&dst[..pos]).unwrap_or("BLEED")
}

fn was_bleeding(entity_id: u32) -> bool {
    // SAFETY: single-threaded guest state.
    unsafe {
        let n = PREV_COUNT.min(MAX_TRACKED);
        let mut i = 0;
        while i < n {
            if PREV_BLEEDING[i] == entity_id {
                return true;
            }
            i += 1;
        }
        false
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn kjk_view_frame() {
    let Some(info) = host::read_frame_info_checked() else {
        return;
    };

    let mut cur_bleeding = [0u32; MAX_TRACKED];
    let mut cur_count = 0usize;

    // Pick the best active bleed to show on the HUD bar: prefer target_entity,
    // then own_entity, then the first active bleeding character.
    let mut chosen_rem_ms: u64 = 0;
    let mut chosen_priority: u8 = 0; // 3 = target, 2 = own, 1 = any

    let emit_vfx = unsafe {
        let elapsed = info.view_ms.saturating_sub(LAST_PULSE_MS);
        elapsed >= 450 || LAST_PULSE_MS == 0
    };
    let mut emitted_any_vfx = false;
    let own_id = info.own_entity_id();
    let target_id = info.target_entity_id();

    let comp_buf = unsafe { &mut *core::ptr::addr_of_mut!(COMP_BUF) };
    host::for_each_component(0, comp_buf, |entity_id, bytes| {
        if let Some(end_ms) = read_u64_le(bytes, 0)
            && info.view_ms < end_ms
        {
            let rem_ms = end_ms - info.view_ms;
            if cur_count < MAX_TRACKED {
                cur_bleeding[cur_count] = entity_id;
                cur_count += 1;
            }
            let prio = if target_id == Some(entity_id) {
                3
            } else if own_id == Some(entity_id) {
                2
            } else {
                1
            };
            if prio > chosen_priority || (prio == chosen_priority && rem_ms > chosen_rem_ms) {
                chosen_priority = prio;
                chosen_rem_ms = rem_ms;
            }

            // Look up entity position for crimson VFX + new-bleed spatial audio cue.
            if let Some(ent) = host::read_entity_by_id_checked(entity_id) {
                let is_new = !was_bleeding(entity_id);
                if is_new {
                    host::play_audio_3d(
                        "audio/pulse.wav",
                        [ent.pos[0], ent.pos[1], ent.pos[2] + 1.0],
                        Some(entity_id),
                        0,
                        0.9,
                        1.0,
                    );
                }
                if is_new || emit_vfx {
                    emitted_any_vfx = true;
                    host::emit_light(
                        [ent.pos[0], ent.pos[1], ent.pos[2] + 1.1],
                        [0.85, 0.08, 0.15],
                        2.4,
                        2.2,
                        400,
                    );
                    host::emit_particle_burst(
                        [ent.pos[0], ent.pos[1], ent.pos[2] + 1.0],
                        [0.0, 0.0, 1.0],
                        [0.78, 0.08, 0.16],
                        12,
                        0.45,
                        350,
                    );
                }
            }
        }
    });

    // Save current bleeding set for next frame's new-bleed edge detection.
    unsafe {
        PREV_BLEEDING[..cur_count].copy_from_slice(&cur_bleeding[..cur_count]);
        PREV_COUNT = cur_count;
        if emitted_any_vfx {
            LAST_PULSE_MS = info.view_ms;
        }
    }

    if chosen_priority > 0 {
        let clamped_rem = chosen_rem_ms.min(BLEED_DURATION_MS);
        let mut label_buf = [0u8; 24];
        let label = format_bleed_label(clamped_rem, &mut label_buf);
        host::set_bus_bool("active", true);
        host::set_bus_ratio("ratio", clamped_rem as f32, BLEED_DURATION_MS as f32);
        host::set_bus_str("label", label);
        host::set_bus_color("color", [0.784, 0.078, 0.157]);
    } else {
        host::set_bus_bool("active", false);
        host::set_bus_ratio("ratio", 0.0, BLEED_DURATION_MS as f32);
        host::remove_bus_key("label");
        host::remove_bus_key("color");
    }
}
