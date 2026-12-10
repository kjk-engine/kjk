#![no_std]

use core::panic::PanicInfo;

use mod_abi::view::{
    VIEW_ABI_VERSION_V1, ViewCompHeader, ViewEntity, ViewFrameInfo, ViewNoticeHeader, align4,
};

#[panic_handler]
fn panic(_: &PanicInfo) -> ! {
    core::arch::wasm32::unreachable()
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
    fn bus_set_bool(key_ptr: *const u8, key_len: u32, value: i32) -> i32;
    fn bus_set_i64(key_ptr: *const u8, key_len: u32, value: i64) -> i32;
    fn bus_set_str(key_ptr: *const u8, key_len: u32, val_ptr: *const u8, val_len: u32) -> i32;
    fn bus_set_color(key_ptr: *const u8, key_len: u32, r: f32, g: f32, b: f32) -> i32;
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

fn set_str(key: &[u8], val: &[u8]) {
    unsafe {
        bus_set_str(key.as_ptr(), key.len() as u32, val.as_ptr(), val.len() as u32);
    }
}

fn set_bool(key: &[u8], val: bool) {
    unsafe {
        bus_set_bool(key.as_ptr(), key.len() as u32, i32::from(val));
    }
}

fn set_int(key: &[u8], val: i64) {
    unsafe {
        bus_set_i64(key.as_ptr(), key.len() as u32, val);
    }
}

fn set_color(key: &[u8], r: f32, g: f32, b: f32) {
    unsafe {
        bus_set_color(key.as_ptr(), key.len() as u32, r, g, b);
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn kjk_view_frame() {
    let mut info = ViewFrameInfo::default();
    if unsafe { read_frame_info(&mut info) } <= 0 {
        return;
    }

    // Consume weave proc notices to spawn impact sparks at the target.
    let notice_ptr = core::ptr::addr_of_mut!(NOTICE_BUF).cast::<u8>();
    let n_cap = 512usize;
    let n_count = unsafe { read_notices_batch(0, notice_ptr, n_cap as u32) };
    if n_count > 0 {
        let mut pos = 0usize;
        let hdr_size = core::mem::size_of::<ViewNoticeHeader>();
        for _ in 0..n_count {
            if pos + hdr_size > n_cap {
                break;
            }
            let hdr = unsafe { notice_ptr.add(pos).cast::<ViewNoticeHeader>().read_unaligned() };
            pos += hdr_size;
            let len = usize::from(hdr.len);
            if pos + len > n_cap {
                break;
            }
            if len >= 4 {
                let target_id = u32::from_le_bytes(unsafe {
                    [
                        *notice_ptr.add(pos),
                        *notice_ptr.add(pos + 1),
                        *notice_ptr.add(pos + 2),
                        *notice_ptr.add(pos + 3),
                    ]
                });
                let mut target = ViewEntity::default();
                if unsafe { read_entity_by_id(target_id, &mut target) } > 0 {
                    let (r, g, b) = if hdr.tag == NOTICE_BLASTER_PROC {
                        (1.0, 0.55, 0.15)
                    } else if hdr.tag == NOTICE_SABER_PROC {
                        (0.35, 0.80, 1.0)
                    } else {
                        (1.0, 1.0, 1.0)
                    };
                    unsafe {
                        emit_burst(
                            target.pos[0],
                            target.pos[1],
                            target.pos[2] + 1.0,
                            0.0,
                            0.0,
                            1.0,
                            r,
                            g,
                            b,
                            10,
                            0.55,
                            220,
                        );
                    }
                }
            }
            pos += align4(len);
        }
    }

    // Paginate `read_component_batch` so large encounters never truncate,
    // preferring the local player's weave state on `info.target_entity`.
    let mut best_combo: u16 = 0;
    let mut best_state: u8 = 0;
    let mut matched_target = false;
    let now_lo = info.view_ms as u32;
    let comp_ptr = core::ptr::addr_of_mut!(COMP_BUF).cast::<u8>();
    let c_cap = 512usize;
    let hdr_size = core::mem::size_of::<ViewCompHeader>();
    let mut start: u32 = 0;
    loop {
        let c_count = unsafe { read_component_batch(0, start, comp_ptr, c_cap as u32) };
        if c_count <= 0 {
            break;
        }
        let mut pos = 0usize;
        for _ in 0..c_count {
            if pos + hdr_size > c_cap {
                break;
            }
            let hdr = unsafe { comp_ptr.add(pos).cast::<ViewCompHeader>().read_unaligned() };
            pos += hdr_size;
            let len = usize::from(hdr.len);
            if pos + len > c_cap {
                break;
            }
            if len >= 12 {
                let slice = unsafe { core::slice::from_raw_parts(comp_ptr.add(pos), 12) };
                let state = slice[0];
                let combo = u16::from_le_bytes([slice[2], slice[3]]);
                let expires = u32::from_le_bytes([slice[4], slice[5], slice[6], slice[7]]);
                let attacker = u32::from_le_bytes([slice[8], slice[9], slice[10], slice[11]]);
                let active = state != 0 && expires.wrapping_sub(now_lo) <= 4000;
                let own_prime = attacker == info.own_entity || info.own_entity == 0;
                if active && own_prime {
                    let is_target = hdr.entity_id == info.target_entity && info.target_entity != 0;
                    if is_target || (!matched_target && combo >= best_combo) {
                        best_combo = combo;
                        best_state = state;
                        if is_target {
                            matched_target = true;
                        }
                    }
                }
            }
            pos += align4(len);
        }
        start = start.saturating_add(c_count as u32);
        if start >= 512 {
            break;
        }
    }

    set_bool(b"weave_active", best_state != 0);
    set_int(b"combo_count", i64::from(best_combo));
    match best_state {
        WEAVE_SABER_PRIMED => {
            set_str(b"weave_label", b"BLASTER +35%");
            set_color(b"weave_color", 1.0, 0.58, 0.18);
        }
        WEAVE_BLASTER_PRIMED => {
            set_str(b"weave_label", b"SABER +30%");
            set_color(b"weave_color", 0.35, 0.82, 1.0);
        }
        _ => {
            set_str(b"weave_label", b"HYBRID READY");
            set_color(b"weave_color", 0.72, 0.76, 0.82);
        }
    }
}
