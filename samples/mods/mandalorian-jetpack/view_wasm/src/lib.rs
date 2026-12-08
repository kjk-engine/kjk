#![no_std]

use core::panic::PanicInfo;

use mod_abi::read_u32_le;
use mod_abi::view::{VIEW_ABI_VERSION_V1, host};

#[panic_handler]
fn panic(_: &PanicInfo) -> ! {
    core::arch::wasm32::unreachable()
}

const STATE_THRUST: u16 = 1 << 0;
const STATE_HOVER: u16 = 1 << 1;
const STATE_OVERHEATED: u16 = 1 << 3;
const STATE_RECHARGING: u16 = 1 << 4;

const BURN_THRUST_PER_SEC: u32 = 250;
const BURN_HOVER_PER_SEC: u32 = 120;
const RECHARGE_PER_SEC: u32 = 220;

static mut COMP_BUF: [u8; 1024] = [0; 1024];
static mut NOTICE_BUF: [u8; 512] = [0; 512];

#[unsafe(no_mangle)]
pub extern "C" fn kjk_view_abi_version() -> i32 {
    VIEW_ABI_VERSION_V1
}

#[unsafe(no_mangle)]
pub extern "C" fn kjk_view_init() {}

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
pub extern "C" fn kjk_view_frame() {
    let Some(info) = host::read_frame_info_checked() else {
        return;
    };

    // Drain all discrete notices (ignition / flameout bursts), auto-paginated.
    let notice_buf = unsafe { &mut *core::ptr::addr_of_mut!(NOTICE_BUF) };
    host::for_each_notice(notice_buf, |_mod_idx, tag, payload| {
        if tag == 1
            && let Some(eid) = read_u32_le(payload, 0)
            && let Some(ent) = host::read_entity_by_id_checked(eid)
        {
            host::emit_particle_burst(
                [ent.pos[0], ent.pos[1], ent.pos[2] + 0.3],
                [0.0, 0.0, -1.0],
                [1.0, 0.65, 0.2],
                18,
                0.8,
                220,
            );
        }
    });

    let mut own_fuel: Option<(u16, u16)> = None;
    let own_id = info.own_entity_id();
    let now32 = info.view_ms as u32;
    let comp_buf = unsafe { &mut *core::ptr::addr_of_mut!(COMP_BUF) };
    host::for_each_component(0, comp_buf, |entity_id, row| {
        let (Some(base_raw), Some(state), Some(changed_ms)) = (
            mod_abi::read_u16_le(row, 0),
            mod_abi::read_u16_le(row, 2),
            read_u32_le(row, 4),
        ) else {
            return;
        };
        let base_fuel = base_raw.min(1000);
        let fuel = eval_fuel(base_fuel, state, changed_ms, now32);

        if own_id == Some(entity_id) {
            own_fuel = Some((fuel, state));
        }

        let thrusting = (state & STATE_THRUST) != 0;
        let hovering =
            !thrusting && (state & STATE_HOVER) != 0 && (state & STATE_RECHARGING) == 0 && fuel > 0;
        if (thrusting || hovering)
            && let Some(ent) = host::read_entity_by_id_checked(entity_id)
        {
            let (sin_y, cos_y) = host::sin_cos_deg(ent.yaw);
            // Dual back-mounted nozzles 0.28 m behind torso, +/- 0.16 m lateral.
            let back_x = -cos_y * 0.28;
            let back_y = -sin_y * 0.28;
            let right_x = sin_y * 0.16;
            let right_y = -cos_y * 0.16;
            let nozzle_z = ent.pos[2] + 0.55;
            let (color, count, rate) = if thrusting {
                ([1.0, 0.52, 0.12], 8u32, 1.15f32)
            } else {
                ([0.35, 0.80, 1.0], 4u32, 0.85f32)
            };
            host::emit_particle_burst(
                [ent.pos[0] + back_x + right_x, ent.pos[1] + back_y + right_y, nozzle_z],
                [0.0, 0.0, -1.0],
                color,
                count,
                0.45,
                120,
            );
            host::emit_particle_burst(
                [ent.pos[0] + back_x - right_x, ent.pos[1] + back_y - right_y, nozzle_z],
                [0.0, 0.0, -1.0],
                color,
                count,
                0.45,
                120,
            );
            host::emit_light(
                [ent.pos[0] + back_x, ent.pos[1] + back_y, nozzle_z],
                color,
                if thrusting { 2.4 } else { 1.2 },
                3.5,
                80,
            );
            host::hold_loop(
                "audio/thruster.wav",
                [ent.pos[0] + back_x, ent.pos[1] + back_y, nozzle_z],
                if thrusting { 0.85 } else { 0.45 },
                rate,
            );
        }
    });

    match own_fuel {
        Some((fuel, state)) => {
            let show =
                fuel < 1000 || (state & (STATE_THRUST | STATE_HOVER | STATE_OVERHEATED)) != 0;
            host::set_bus_bool("visible", show);
            host::set_bus_ratio("fuel_ratio", f32::from(fuel), 1000.0);
            if state & STATE_OVERHEATED != 0 {
                host::set_bus_str("label", "JETPACK OVERHEAT");
                host::set_bus_color("color", [0.95, 0.22, 0.16]);
            } else if state & STATE_THRUST != 0 {
                host::set_bus_str("label", "JETPACK THRUST");
                host::set_bus_color("color", [0.98, 0.56, 0.14]);
            } else if state & STATE_HOVER != 0 {
                host::set_bus_str("label", "JETPACK HOVER");
                host::set_bus_color("color", [0.35, 0.85, 0.98]);
            } else {
                host::set_bus_str("label", "JETPACK RECHARGE");
                host::set_bus_color("color", [0.72, 0.82, 0.40]);
            }
        }
        None => {
            host::set_bus_bool("visible", false);
        }
    }
}
