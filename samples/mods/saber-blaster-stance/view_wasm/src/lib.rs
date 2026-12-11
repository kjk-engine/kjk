#![no_std]

use core::panic::PanicInfo;

use mod_abi::view::{VIEW_ABI_VERSION_V1, host};
use mod_abi::{read_u16_le, read_u32_le};

#[panic_handler]
fn panic(_: &PanicInfo) -> ! {
    core::arch::wasm32::unreachable()
}

const WEAVE_SABER_PRIMED: u8 = 1;
const WEAVE_BLASTER_PRIMED: u8 = 2;
const NOTICE_BLASTER_PROC: u16 = 1;
const NOTICE_SABER_PROC: u16 = 2;

static mut COMP_BUF: [u8; 512] = [0; 512];
static mut NOTICE_BUF: [u8; 512] = [0; 512];

#[unsafe(no_mangle)]
pub extern "C" fn kjk_view_abi_version() -> i32 {
    VIEW_ABI_VERSION_V1
}

#[unsafe(no_mangle)]
pub extern "C" fn kjk_view_init() {}

#[unsafe(no_mangle)]
pub extern "C" fn kjk_view_frame() {
    let Some(info) = host::read_frame_info_checked() else {
        return;
    };

    // Consume all weave proc notices (auto-paginated) to spawn impact sparks at the target.
    let notice_buf = unsafe { &mut *core::ptr::addr_of_mut!(NOTICE_BUF) };
    host::for_each_notice(notice_buf, |_mod_idx, tag, payload| {
        if let Some(target_id) = read_u32_le(payload, 0)
            && let Some(target) = host::read_entity_by_id_checked(target_id)
        {
            let color = if tag == NOTICE_BLASTER_PROC {
                [1.0, 0.55, 0.15]
            } else if tag == NOTICE_SABER_PROC {
                [0.35, 0.80, 1.0]
            } else {
                [1.0, 1.0, 1.0]
            };
            host::emit_particle_burst(
                [target.pos[0], target.pos[1], target.pos[2] + 1.0],
                [0.0, 0.0, 1.0],
                color,
                10,
                0.55,
                220,
            );
        }
    });

    // Paginate `read_component_batch` so large encounters never truncate,
    // preferring the local player's weave state on `info.target_entity_id()`.
    let mut best_combo: u16 = 0;
    let mut best_state: u8 = 0;
    let mut matched_target = false;
    let now_lo = info.view_ms as u32;
    let own_id = info.own_entity_id();
    let target_id = info.target_entity_id();
    let comp_buf = unsafe { &mut *core::ptr::addr_of_mut!(COMP_BUF) };
    host::for_each_component(0, comp_buf, |entity_id, slice| {
        if slice.len() < 12 {
            return;
        }
        let state = slice[0];
        let combo = read_u16_le(slice, 2).unwrap_or(0);
        let expires = read_u32_le(slice, 4).unwrap_or(0);
        let attacker = read_u32_le(slice, 8).unwrap_or(0);
        let active = state != 0 && expires.wrapping_sub(now_lo) <= 4000;
        let own_prime = own_id.is_none_or(|own| attacker == own);
        if active && own_prime {
            let is_target = target_id == Some(entity_id);
            if is_target || (!matched_target && combo >= best_combo) {
                best_combo = combo;
                best_state = state;
                if is_target {
                    matched_target = true;
                }
            }
        }
    });

    host::set_bus_bool("weave_active", best_state != 0);
    host::set_bus_i64("combo_count", i64::from(best_combo));
    match best_state {
        WEAVE_SABER_PRIMED => {
            host::set_bus_str("weave_label", "BLASTER +35%");
            host::set_bus_color("weave_color", [1.0, 0.58, 0.18]);
        }
        WEAVE_BLASTER_PRIMED => {
            host::set_bus_str("weave_label", "SABER +30%");
            host::set_bus_color("weave_color", [0.35, 0.82, 1.0]);
        }
        _ => {
            host::set_bus_str("weave_label", "HYBRID READY");
            host::set_bus_color("weave_color", [0.72, 0.76, 0.82]);
        }
    }
}
