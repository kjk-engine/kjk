//! Client-side presentation WASM module for `sith-bleed-hud`.
//!
//! Subscribes to `sith-bleed:bleed` (`end_ms: u64`, little-endian), compares
//! against `ViewFrameInfo::view_ms`, drives `mod:sith-bleed-hud:{active, ratio,
//! label, color}`, emits a crimson light pulse and burst on bleeding characters,
//! and plays a spatial pulse audio cue (`audio/pulse.wav`) when a character
//! begins bleeding.

#![no_std]

use core::mem::size_of;

use mod_abi::read_u64_le;
use mod_abi::view::{VIEW_ABI_VERSION, ViewCompHeader, ViewEntity, ViewFrameInfo, align4};

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    core::arch::wasm32::unreachable()
}

/// Duration of Force Bleed in milliseconds (12 seconds, matching `sith-bleed`).
const BLEED_DURATION_MS: u64 = 12_000;

/// Maximum bleeding entities tracked for new-bleed audio pulse detection.
const MAX_TRACKED: usize = 32;

/// Scratch buffer for packed component batch reads (32 rows × 16 bytes = 512 B).
const COMP_BUF_LEN: usize = 1024;

#[link(wasm_import_module = "kjk_view")]
unsafe extern "C" {
    fn read_frame_info(dst_ptr: i32) -> i32;
    fn read_entity_by_id(entity_id: i32, dst_ptr: i32) -> i32;
    fn read_component_batch(comp_idx: i32, start: i32, dst_ptr: i32, dst_cap: i32) -> i32;

    fn emit_burst(
        x: f32,
        y: f32,
        z: f32,
        nx: f32,
        ny: f32,
        nz: f32,
        r: f32,
        g: f32,
        b: f32,
        count: i32,
        radius: f32,
        life_ms: i32,
    ) -> i32;
    fn emit_light_pulse(
        x: f32,
        y: f32,
        z: f32,
        r: f32,
        g: f32,
        b: f32,
        strength: f32,
        radius: f32,
        life_ms: i32,
    ) -> i32;

    fn emit_audio_3d(
        path_ptr: i32,
        path_len: i32,
        x: f32,
        y: f32,
        z: f32,
        entity_id: i32,
        channel: i32,
        gain: f32,
        rate: f32,
    ) -> i32;

    fn bus_set_bool(key_ptr: i32, key_len: i32, val: i32) -> i32;
    fn bus_set_ratio(key_ptr: i32, key_len: i32, cur: f32, max: f32) -> i32;
    fn bus_set_str(key_ptr: i32, key_len: i32, val_ptr: i32, val_len: i32) -> i32;
    fn bus_set_color(key_ptr: i32, key_len: i32, r: f32, g: f32, b: f32) -> i32;
    fn bus_remove(key_ptr: i32, key_len: i32) -> i32;
}

static mut PREV_BLEEDING: [u32; MAX_TRACKED] = [0; MAX_TRACKED];
static mut PREV_COUNT: usize = 0;
static mut LAST_PULSE_MS: u64 = 0;
static mut COMP_BUF: [u8; COMP_BUF_LEN] = [0; COMP_BUF_LEN];

const KEY_ACTIVE: &[u8] = b"active";
const KEY_RATIO: &[u8] = b"ratio";
const KEY_LABEL: &[u8] = b"label";
const KEY_COLOR: &[u8] = b"color";
const AUDIO_PULSE: &[u8] = b"audio/pulse.wav";

#[unsafe(no_mangle)]
pub extern "C" fn kjk_view_abi_version() -> i32 {
    VIEW_ABI_VERSION
}

#[unsafe(no_mangle)]
pub extern "C" fn kjk_view_init() {
    // SAFETY: single-threaded WASM guest initialization.
    unsafe {
        PREV_COUNT = 0;
        LAST_PULSE_MS = 0;
    }
}

/// Formats `"BLEED X.Ys"` into `dst` without heap allocation or `core::fmt`.
fn format_bleed_label(rem_ms: u64, dst: &mut [u8; 24]) -> usize {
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
    pos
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
    let mut info = ViewFrameInfo::default();
    // SAFETY: host writes `ViewFrameInfo` into `info`.
    let info_len = unsafe { read_frame_info((&raw mut info) as i32) };
    if info_len < size_of::<ViewFrameInfo>() as i32 {
        return;
    }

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

    let mut batch_start = 0i32;
    loop {
        // SAFETY: single-threaded scratch buffer for paginated component batch reads.
        let count = unsafe {
            read_component_batch(
                0,
                batch_start,
                (&raw mut COMP_BUF).cast::<u8>() as i32,
                COMP_BUF_LEN as i32,
            )
        };
        if count <= 0 {
            break;
        }
        let mut offset = 0usize;
        let mut i = 0i32;
        while i < count && offset + size_of::<ViewCompHeader>() <= COMP_BUF_LEN {
            // SAFETY: bounds checked above, 4-byte aligned records.
            let hdr: ViewCompHeader = unsafe {
                let ptr = (&raw const COMP_BUF).cast::<u8>().add(offset);
                ptr.cast::<ViewCompHeader>().read_unaligned()
            };
            offset += size_of::<ViewCompHeader>();
            let pay_len = usize::from(hdr.len);
            let padded = align4(pay_len);
            if offset + padded > COMP_BUF_LEN {
                break;
            }
            if pay_len >= 8 {
                let bytes = unsafe {
                    core::slice::from_raw_parts((&raw const COMP_BUF).cast::<u8>().add(offset), 8)
                };
                if let Some(end_ms) = read_u64_le(bytes, 0)
                    && info.view_ms < end_ms
                {
                    let rem_ms = end_ms - info.view_ms;
                    if cur_count < MAX_TRACKED {
                        cur_bleeding[cur_count] = hdr.entity_id;
                        cur_count += 1;
                    }
                    let prio = if hdr.entity_id == info.target_entity {
                        3
                    } else if hdr.entity_id == info.own_entity {
                        2
                    } else {
                        1
                    };
                    if prio > chosen_priority || (prio == chosen_priority && rem_ms > chosen_rem_ms)
                    {
                        chosen_priority = prio;
                        chosen_rem_ms = rem_ms;
                    }

                    // Look up entity position for crimson VFX + new-bleed spatial audio cue.
                    let mut ent = ViewEntity::default();
                    let found =
                        unsafe { read_entity_by_id(hdr.entity_id as i32, (&raw mut ent) as i32) };
                    if found == 1 {
                        let is_new = !was_bleeding(hdr.entity_id);
                        if is_new {
                            unsafe {
                                emit_audio_3d(
                                    AUDIO_PULSE.as_ptr() as i32,
                                    AUDIO_PULSE.len() as i32,
                                    ent.pos[0],
                                    ent.pos[1],
                                    ent.pos[2] + 1.0,
                                    hdr.entity_id as i32,
                                    0,
                                    0.9,
                                    1.0,
                                );
                            }
                        }
                        if is_new || emit_vfx {
                            emitted_any_vfx = true;
                            unsafe {
                                emit_light_pulse(
                                    ent.pos[0],
                                    ent.pos[1],
                                    ent.pos[2] + 1.1,
                                    0.85,
                                    0.08,
                                    0.15,
                                    2.4,
                                    2.2,
                                    400,
                                );
                                emit_burst(
                                    ent.pos[0],
                                    ent.pos[1],
                                    ent.pos[2] + 1.0,
                                    0.0,
                                    0.0,
                                    1.0,
                                    0.78,
                                    0.08,
                                    0.16,
                                    12,
                                    0.45,
                                    350,
                                );
                            }
                        }
                    }
                }
            }
            offset += padded;
            i += 1;
        }
        batch_start = batch_start.saturating_add(count);
    }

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
        let label_len = format_bleed_label(clamped_rem, &mut label_buf);
        unsafe {
            bus_set_bool(KEY_ACTIVE.as_ptr() as i32, KEY_ACTIVE.len() as i32, 1);
            bus_set_ratio(
                KEY_RATIO.as_ptr() as i32,
                KEY_RATIO.len() as i32,
                clamped_rem as f32,
                BLEED_DURATION_MS as f32,
            );
            bus_set_str(
                KEY_LABEL.as_ptr() as i32,
                KEY_LABEL.len() as i32,
                label_buf.as_ptr() as i32,
                label_len as i32,
            );
            bus_set_color(
                KEY_COLOR.as_ptr() as i32,
                KEY_COLOR.len() as i32,
                0.784,
                0.078,
                0.157,
            );
        }
    } else {
        unsafe {
            bus_set_bool(KEY_ACTIVE.as_ptr() as i32, KEY_ACTIVE.len() as i32, 0);
            bus_set_ratio(
                KEY_RATIO.as_ptr() as i32,
                KEY_RATIO.len() as i32,
                0.0,
                BLEED_DURATION_MS as f32,
            );
            bus_remove(KEY_LABEL.as_ptr() as i32, KEY_LABEL.len() as i32);
            bus_remove(KEY_COLOR.as_ptr() as i32, KEY_COLOR.len() as i32);
        }
    }
}
