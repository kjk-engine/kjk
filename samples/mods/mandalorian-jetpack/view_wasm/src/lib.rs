#![no_std]

use core::panic::PanicInfo;

use mod_abi::NO_ID;
use mod_abi::view::{
    VIEW_ABI_VERSION_V1, ViewCompHeader, ViewEntity, ViewFrameInfo, ViewNoticeHeader, align4,
};

#[panic_handler]
fn panic(_: &PanicInfo) -> ! {
    core::arch::wasm32::unreachable()
}

#[link(wasm_import_module = "kjk")]
unsafe extern "C" {
    fn sin_cos_deg(degrees: f32) -> u64;
}

#[link(wasm_import_module = "kjk_view")]
unsafe extern "C" {
    fn read_frame_info(dst: *mut ViewFrameInfo) -> i32;
    fn read_entity_by_id(entity_id: u32, dst: *mut ViewEntity) -> i32;
    fn read_component_batch(comp_idx: u32, start: u32, dst: *mut u8, cap: u32) -> i32;
    fn read_notices_batch(start: u32, dst: *mut u8, cap: u32) -> i32;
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
        count: u32,
        radius: f32,
        life_ms: u32,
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
        life_ms: u32,
    ) -> i32;
    fn hold_audio_loop(
        path_ptr: *const u8,
        path_len: u32,
        x: f32,
        y: f32,
        z: f32,
        gain: f32,
        rate: f32,
    ) -> i32;
    fn bus_set_bool(key_ptr: *const u8, key_len: u32, value: i32) -> i32;
    fn bus_set_ratio(key_ptr: *const u8, key_len: u32, num: f32, den: f32) -> i32;
    fn bus_set_str(key_ptr: *const u8, key_len: u32, val_ptr: *const u8, val_len: u32) -> i32;
    fn bus_set_color(key_ptr: *const u8, key_len: u32, r: f32, g: f32, b: f32) -> i32;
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

fn unpack_sin_cos(packed: u64) -> (f32, f32) {
    (
        f32::from_bits(packed as u32),
        f32::from_bits((packed >> 32) as u32),
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn kjk_view_frame() {
    let mut info = ViewFrameInfo::default();
    if unsafe { read_frame_info(&raw mut info) } <= 0 {
        return;
    }

    // Drain any discrete notices (ignition / flameout bursts).
    let n_cap = core::mem::size_of::<[u8; 512]>();
    let n_count = unsafe { read_notices_batch(0, (&raw mut NOTICE_BUF).cast(), n_cap as u32) };
    if n_count > 0 {
        let mut pos = 0usize;
        for _ in 0..n_count {
            if pos + core::mem::size_of::<ViewNoticeHeader>() > n_cap {
                break;
            }
            let hdr = unsafe {
                (&raw const NOTICE_BUF)
                    .cast::<u8>()
                    .add(pos)
                    .cast::<ViewNoticeHeader>()
                    .read_unaligned()
            };
            pos += core::mem::size_of::<ViewNoticeHeader>();
            let plen = usize::from(hdr.len);
            if pos + plen > n_cap {
                break;
            }
            if hdr.tag == 1 && plen >= 4 {
                let eid = unsafe {
                    u32::from_le_bytes(
                        *(&raw const NOTICE_BUF)
                            .cast::<u8>()
                            .add(pos)
                            .cast::<[u8; 4]>(),
                    )
                };
                let mut ent = ViewEntity::default();
                if unsafe { read_entity_by_id(eid, &raw mut ent) } > 0 {
                    unsafe {
                        emit_burst(
                            ent.pos[0],
                            ent.pos[1],
                            ent.pos[2] + 0.3,
                            0.0,
                            0.0,
                            -1.0,
                            1.0,
                            0.65,
                            0.2,
                            18,
                            0.8,
                            220,
                        );
                    }
                }
            }
            pos += align4(plen);
        }
    }

    let mut own_fuel: Option<(u16, u16)> = None;
    let now32 = info.view_ms as u32;
    let c_cap = core::mem::size_of::<[u8; 1024]>();
    let c_count = unsafe { read_component_batch(0, 0, (&raw mut COMP_BUF).cast(), c_cap as u32) };
    if c_count > 0 {
        let mut pos = 0usize;
        for _ in 0..c_count {
            if pos + core::mem::size_of::<ViewCompHeader>() > c_cap {
                break;
            }
            let hdr = unsafe {
                (&raw const COMP_BUF)
                    .cast::<u8>()
                    .add(pos)
                    .cast::<ViewCompHeader>()
                    .read_unaligned()
            };
            pos += core::mem::size_of::<ViewCompHeader>();
            let plen = usize::from(hdr.len);
            if pos + plen > c_cap {
                break;
            }
            if plen >= 8 {
                let row = unsafe {
                    core::slice::from_raw_parts((&raw const COMP_BUF).cast::<u8>().add(pos), 8)
                };
                let base_fuel = u16::from_le_bytes([row[0], row[1]]).min(1000);
                let state = u16::from_le_bytes([row[2], row[3]]);
                let changed_ms = u32::from_le_bytes([row[4], row[5], row[6], row[7]]);
                let fuel = eval_fuel(base_fuel, state, changed_ms, now32);

                if hdr.entity_id == info.own_entity && info.own_entity != NO_ID {
                    own_fuel = Some((fuel, state));
                }

                let thrusting = (state & STATE_THRUST) != 0;
                let hovering = !thrusting && (state & STATE_HOVER) != 0 && (state & STATE_RECHARGING) == 0 && fuel > 0;
                if thrusting || hovering {
                    let mut ent = ViewEntity::default();
                    if unsafe { read_entity_by_id(hdr.entity_id, &raw mut ent) } > 0 {
                        let (sin_y, cos_y) = unpack_sin_cos(unsafe { sin_cos_deg(ent.yaw) });
                        // Dual back-mounted nozzles 0.28 m behind torso, +/- 0.16 m lateral.
                        let back_x = -cos_y * 0.28;
                        let back_y = -sin_y * 0.28;
                        let right_x = sin_y * 0.16;
                        let right_y = -cos_y * 0.16;
                        let nozzle_z = ent.pos[2] + 0.55;
                        let (r, g, b, count, rate) = if thrusting {
                            (1.0, 0.52, 0.12, 8u32, 1.15f32)
                        } else {
                            (0.35, 0.80, 1.0, 4u32, 0.85f32)
                        };
                        unsafe {
                            emit_burst(
                                ent.pos[0] + back_x + right_x,
                                ent.pos[1] + back_y + right_y,
                                nozzle_z,
                                0.0,
                                0.0,
                                -1.0,
                                r,
                                g,
                                b,
                                count,
                                0.45,
                                120,
                            );
                            emit_burst(
                                ent.pos[0] + back_x - right_x,
                                ent.pos[1] + back_y - right_y,
                                nozzle_z,
                                0.0,
                                0.0,
                                -1.0,
                                r,
                                g,
                                b,
                                count,
                                0.45,
                                120,
                            );
                            emit_light_pulse(
                                ent.pos[0] + back_x,
                                ent.pos[1] + back_y,
                                nozzle_z,
                                r,
                                g,
                                b,
                                if thrusting { 2.4 } else { 1.2 },
                                3.5,
                                80,
                            );
                            let audio = b"audio/thruster.wav";
                            hold_audio_loop(
                                audio.as_ptr(),
                                audio.len() as u32,
                                ent.pos[0] + back_x,
                                ent.pos[1] + back_y,
                                nozzle_z,
                                if thrusting { 0.85 } else { 0.45 },
                                rate,
                            );
                        }
                    }
                }
            }
            pos += align4(plen);
        }
    }

    let visible_key = b"visible";
    let ratio_key = b"fuel_ratio";
    let label_key = b"label";
    let color_key = b"color";
    match own_fuel {
        Some((fuel, state)) => {
            let show = fuel < 1000 || (state & (STATE_THRUST | STATE_HOVER | STATE_OVERHEATED)) != 0;
            unsafe {
                bus_set_bool(visible_key.as_ptr(), visible_key.len() as u32, i32::from(show));
                bus_set_ratio(ratio_key.as_ptr(), ratio_key.len() as u32, f32::from(fuel), 1000.0);
                if state & STATE_OVERHEATED != 0 {
                    let lbl = b"JETPACK OVERHEAT";
                    bus_set_str(label_key.as_ptr(), label_key.len() as u32, lbl.as_ptr(), lbl.len() as u32);
                    bus_set_color(color_key.as_ptr(), color_key.len() as u32, 0.95, 0.22, 0.16);
                } else if state & STATE_THRUST != 0 {
                    let lbl = b"JETPACK THRUST";
                    bus_set_str(label_key.as_ptr(), label_key.len() as u32, lbl.as_ptr(), lbl.len() as u32);
                    bus_set_color(color_key.as_ptr(), color_key.len() as u32, 0.98, 0.56, 0.14);
                } else if state & STATE_HOVER != 0 {
                    let lbl = b"JETPACK HOVER";
                    bus_set_str(label_key.as_ptr(), label_key.len() as u32, lbl.as_ptr(), lbl.len() as u32);
                    bus_set_color(color_key.as_ptr(), color_key.len() as u32, 0.35, 0.85, 0.98);
                } else {
                    let lbl = b"JETPACK RECHARGE";
                    bus_set_str(label_key.as_ptr(), label_key.len() as u32, lbl.as_ptr(), lbl.len() as u32);
                    bus_set_color(color_key.as_ptr(), color_key.len() as u32, 0.72, 0.82, 0.40);
                }
            }
        }
        None => unsafe {
            bus_set_bool(visible_key.as_ptr(), visible_key.len() as u32, 0);
        },
    }
}
