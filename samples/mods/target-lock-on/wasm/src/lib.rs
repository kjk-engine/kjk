#![no_std]

use core::panic::PanicInfo;

use mod_abi::NO_ID;
use mod_abi::view::{
    VIEW_ABI_VERSION, ViewEntity, ViewEntityExt, ViewFrameInfo, ViewInputState, WorldMarkerDesc,
    entity_flags, frame_flags, look_steer_flags, look_steer_status, marker_flags, marker_style,
};

#[panic_handler]
fn panic(_: &PanicInfo) -> ! {
    core::arch::wasm32::unreachable()
}

#[link(wasm_import_module = "kjk")]
unsafe extern "C" {
    fn sin_cos_deg(degrees: f32) -> u64;
    fn atan2_deg(y: f32, x: f32) -> f32;
}

#[link(wasm_import_module = "kjk_view")]
unsafe extern "C" {
    fn read_frame_info(dst: *mut ViewFrameInfo) -> i32;
    fn read_entities_batch(start: u32, dst: *mut ViewEntity, cap: u32) -> i32;
    fn read_entity_by_id(entity_id: u32, dst: *mut ViewEntity) -> i32;
    fn read_entity_ext(entity_id: u32, dst: *mut ViewEntityExt) -> i32;
    fn read_view_inputs(dst: *mut ViewInputState) -> i32;
    fn has_los(ax: f32, ay: f32, az: f32, bx: f32, by: f32, bz: f32) -> i32;
    fn set_look_steer(yaw_deg: f32, pitch_deg: f32, blend: f32, flags: i32) -> i32;
    fn set_camera_additive(
        ox: f32,
        oy: f32,
        oz: f32,
        dp: f32,
        dy: f32,
        dr: f32,
        dfov: f32,
        shake_amp: f32,
        shake_freq: f32,
    ) -> i32;
    fn set_world_marker(desc: *const WorldMarkerDesc) -> i32;
    fn bus_set_bool(key_ptr: *const u8, key_len: u32, value: i32) -> i32;
    fn bus_set_ratio(key_ptr: *const u8, key_len: u32, num: f32, den: f32) -> i32;
    fn bus_set_str(key_ptr: *const u8, key_len: u32, val_ptr: *const u8, val_len: u32) -> i32;
}

const TAG_TOGGLE: u64 = 1 << 0;
const TAG_PREV: u64 = 1 << 1;
const TAG_NEXT: u64 = 1 << 2;

const ACQUIRE_RANGE_M: f32 = 26.0;
const BREAK_RANGE_M: f32 = 30.0;
const LOS_GRACE_SECS: f32 = 1.0;
const SWITCH_COOLDOWN_SECS: f32 = 0.25;
const MOUSE_FLICK_PX: f32 = 28.0;
const STICK_FLICK: f32 = 0.78;
const MAX_SCAN: usize = 64;

struct LockState {
    target_id: u32,
    los_lost_secs: f32,
    switch_cd_secs: f32,
}

static mut STATE: LockState = LockState {
    target_id: NO_ID,
    los_lost_secs: 0.0,
    switch_cd_secs: 0.0,
};

static mut ENTITY_BUF: [ViewEntity; MAX_SCAN] = [ViewEntity {
    id: 0,
    flags: 0,
    pos: [0.0; 3],
    yaw: 0.0,
    hp: 0,
    max_hp: 0,
    fp: 0,
    max_fp: 0,
    anim_id: 0,
    faction: 0,
    pad0: 0,
    pad1: 0,
}; MAX_SCAN];

#[unsafe(no_mangle)]
pub extern "C" fn kjk_view_abi_version() -> i32 {
    VIEW_ABI_VERSION
}

#[unsafe(no_mangle)]
pub extern "C" fn kjk_view_init() {
    unsafe {
        let s = &mut *core::ptr::addr_of_mut!(STATE);
        s.target_id = NO_ID;
        s.los_lost_secs = 0.0;
        s.switch_cd_secs = 0.0;
    }
}

fn unpack_sin_cos(packed: u64) -> (f32, f32) {
    (
        f32::from_bits(packed as u32),
        f32::from_bits((packed >> 32) as u32),
    )
}

fn wrap_deg(mut deg: f32) -> f32 {
    while deg > 180.0 {
        deg -= 360.0;
    }
    while deg < -180.0 {
        deg += 360.0;
    }
    deg
}

fn sqrt_approx(x: f32) -> f32 {
    if x <= 0.0 {
        return 0.0;
    }
    let mut g = x;
    // Four Newton-Raphson iterations suffice for sub-millimetre accuracy.
    let mut i = 0;
    while i < 6 {
        g = 0.5 * (g + x / g);
        i += 1;
    }
    g
}

fn dist3(a: [f32; 3], b: [f32; 3]) -> f32 {
    let dx = b[0] - a[0];
    let dy = b[1] - a[1];
    let dz = b[2] - a[2];
    sqrt_approx(dx * dx + dy * dy + dz * dz)
}

fn is_valid_hostile(e: &ViewEntity, own_id: u32) -> bool {
    e.id != own_id
        && (e.flags & entity_flags::ALIVE) != 0
        && (e.flags & entity_flags::HOSTILE) != 0
        && (e.flags & entity_flags::TARGETABLE) != 0
        && e.hp > 0
}

fn eye_of(pos: [f32; 3]) -> [f32; 3] {
    [pos[0], pos[1], pos[2] + 1.5]
}

fn aim_of(id: u32, pos: [f32; 3]) -> [f32; 3] {
    let mut ext = ViewEntityExt::default();
    if unsafe { read_entity_ext(id, &raw mut ext) } > 0 {
        ext.aim_pos
    } else {
        [pos[0], pos[1], pos[2] + 1.0]
    }
}

fn pick_target(own: &ViewEntity, current_id: u32, dir: i32) -> u32 {
    let buf_ptr = core::ptr::addr_of_mut!(ENTITY_BUF).cast::<ViewEntity>();
    let cap = (MAX_SCAN * core::mem::size_of::<ViewEntity>()) as u32;
    let count = unsafe { read_entities_batch(0, buf_ptr, cap) };
    if count <= 0 {
        return NO_ID;
    }
    let n = (count as usize).min(MAX_SCAN);
    let (sin_y, cos_y) = unpack_sin_cos(unsafe { sin_cos_deg(own.yaw) });
    let fwd = [cos_y, sin_y];
    let own_eye = eye_of(own.pos);

    let mut best_id = NO_ID;
    let mut best_score = 1e9_f32;
    let mut los_checked = 0usize;

    let mut i = 0;
    while i < n {
        let e = unsafe { *buf_ptr.add(i) };
        i += 1;
        if !is_valid_hostile(&e, own.id) {
            continue;
        }
        if dir != 0 && e.id == current_id {
            continue;
        }
        let d = dist3(own.pos, e.pos);
        if d > ACQUIRE_RANGE_M || d < 0.05 {
            continue;
        }
        let dx = e.pos[0] - own.pos[0];
        let dy = e.pos[1] - own.pos[1];
        let to_yaw = unsafe { atan2_deg(dy, dx) };
        let rel = wrap_deg(to_yaw - own.yaw);
        if dir < 0 && rel <= 2.0 {
            // Switch left = positive CCW yaw in game coords (+rel).
            continue;
        }
        if dir > 0 && rel >= -2.0 {
            // Switch right = negative CW yaw in game coords (-rel).
            continue;
        }
        let dot = (dx * fwd[0] + dy * fwd[1]) / d;
        // Prefer targets near screen center and close by.
        let score = if dir == 0 {
            d + (1.0 - dot) * 14.0
        } else {
            let abs_rel = if rel < 0.0 { -rel } else { rel };
            abs_rel + d * 0.4
        };
        if score >= best_score {
            continue;
        }
        if los_checked < 10 {
            los_checked += 1;
            let aim = aim_of(e.id, e.pos);
            let clear = unsafe {
                has_los(own_eye[0], own_eye[1], own_eye[2], aim[0], aim[1], aim[2])
            };
            if clear <= 0 {
                continue;
            }
        }
        best_score = score;
        best_id = e.id;
    }
    best_id
}

fn publish_bus(locked: bool, hp: i32, max_hp: i32, status: &[u8]) {
    unsafe {
        bus_set_bool(b"locked".as_ptr(), 6, i32::from(locked));
        bus_set_str(b"status".as_ptr(), 6, status.as_ptr(), status.len() as u32);
        if locked && max_hp > 0 {
            bus_set_ratio(
                b"target_hp".as_ptr(),
                9,
                (hp.max(0)) as f32,
                max_hp as f32,
            );
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn kjk_view_frame() {
    let mut info = ViewFrameInfo::default();
    if unsafe { read_frame_info(&raw mut info) } <= 0 {
        return;
    }
    let s = unsafe { &mut *core::ptr::addr_of_mut!(STATE) };
    let blocked_flags = frame_flags::PAUSED
        | frame_flags::TALKING
        | frame_flags::CAMERA_TAKEN
        | frame_flags::UI_OPEN;
    if (info.flags & blocked_flags) != 0
        || (info.flags & frame_flags::LOOK_STEER_ALLOWED) == 0
        || info.own_entity == NO_ID
    {
        s.target_id = NO_ID;
        s.los_lost_secs = 0.0;
        publish_bus(false, 0, 1, b"UNLOCKED");
        return;
    }

    let mut own = ViewEntity::default();
    if unsafe { read_entity_by_id(info.own_entity, &raw mut own) } <= 0
        || (own.flags & entity_flags::ALIVE) == 0
    {
        s.target_id = NO_ID;
        publish_bus(false, 0, 1, b"UNLOCKED");
        return;
    }

    let mut inp = ViewInputState::default();
    let _ = unsafe { read_view_inputs(&raw mut inp) };

    let dt = info.dt_secs.clamp(0.0, 0.1);
    s.switch_cd_secs = (s.switch_cd_secs - dt).max(0.0);

    // Toggle lock on/off.
    if (inp.pressed_mask & TAG_TOGGLE) != 0 {
        if s.target_id != NO_ID {
            s.target_id = NO_ID;
            s.los_lost_secs = 0.0;
        } else {
            s.target_id = pick_target(&own, NO_ID, 0);
            s.los_lost_secs = 0.0;
        }
    }

    // Target cycling via Q/E or mouse/right-stick flick while locked.
    if s.target_id != NO_ID && s.switch_cd_secs <= 0.0 {
        let mut switch_dir = 0i32;
        if (inp.pressed_mask & TAG_PREV) != 0 {
            switch_dir = -1;
        } else if (inp.pressed_mask & TAG_NEXT) != 0 {
            switch_dir = 1;
        } else if inp.mouse_dx <= -MOUSE_FLICK_PX || inp.stick_rx <= -STICK_FLICK {
            switch_dir = -1;
        } else if inp.mouse_dx >= MOUSE_FLICK_PX || inp.stick_rx >= STICK_FLICK {
            switch_dir = 1;
        }
        if switch_dir != 0 {
            let next = pick_target(&own, s.target_id, switch_dir);
            if next != NO_ID {
                s.target_id = next;
                s.los_lost_secs = 0.0;
                s.switch_cd_secs = SWITCH_COOLDOWN_SECS;
            }
        }
    }

    if s.target_id == NO_ID {
        publish_bus(false, 0, 1, b"UNLOCKED");
        return;
    }

    // Validate currently locked target (alive, visible, in range, LOS).
    let mut target = ViewEntity::default();
    if unsafe { read_entity_by_id(s.target_id, &raw mut target) } <= 0
        || !is_valid_hostile(&target, own.id)
    {
        s.target_id = NO_ID;
        s.los_lost_secs = 0.0;
        publish_bus(false, 0, 1, b"TARGET LOST");
        return;
    }

    let aim = aim_of(target.id, target.pos);
    let own_eye = eye_of(own.pos);
    let dist = dist3(own_eye, aim);
    if dist > BREAK_RANGE_M || dist < 0.05 {
        s.target_id = NO_ID;
        s.los_lost_secs = 0.0;
        publish_bus(false, 0, 1, b"OUT OF RANGE");
        return;
    }

    let los = unsafe { has_los(own_eye[0], own_eye[1], own_eye[2], aim[0], aim[1], aim[2]) };
    if los <= 0 {
        s.los_lost_secs += dt;
        if s.los_lost_secs >= LOS_GRACE_SECS {
            s.target_id = NO_ID;
            s.los_lost_secs = 0.0;
            publish_bus(false, 0, 1, b"NO LINE OF SIGHT");
            return;
        }
    } else {
        s.los_lost_secs = 0.0;
    }

    // Compute world yaw and pitch from own eye to target chest (`aim_pos`).
    let dx = aim[0] - own_eye[0];
    let dy = aim[1] - own_eye[1];
    let dz = aim[2] - own_eye[2];
    let horiz = sqrt_approx(dx * dx + dy * dy).max(0.01);
    let yaw_deg = unsafe { atan2_deg(dy, dx) };
    // In JA/kjk coordinates, positive pitch looks DOWN, negative looks UP.
    let pitch_deg = -(unsafe { atan2_deg(dz, horiz) }).clamp(-55.0, 55.0);

    // Smooth framerate-independent look steering + subtle lock-on framing + crisp diamond marker.
    const STEER_BLEND: f32 = 0.6;
    let marker = WorldMarkerDesc {
        size: core::mem::size_of::<WorldMarkerDesc>() as u32,
        id: 1,
        entity_id: target.id,
        style: marker_style::DIAMOND,
        flags: marker_flags::DEPTH_SORT,
        pos: aim,
        color: [0.98, 0.76, 0.22, 0.95],
        size_px: 24.0,
        reserved: [0; 3],
    };
    let steer_res = unsafe {
        set_look_steer(
            yaw_deg,
            pitch_deg,
            STEER_BLEND,
            (look_steer_flags::STEER_PITCH | look_steer_flags::SUPPRESS_LOOK) as i32,
        )
    };
    if steer_res == look_steer_status::DENIED {
        s.target_id = NO_ID;
        s.los_lost_secs = 0.0;
        publish_bus(false, 0, 1, b"UNLOCKED");
        return;
    }
    unsafe {
        set_camera_additive(0.0, 0.0, 0.14, 0.0, 0.0, 0.0, -3.0, 0.0, 0.0);
        set_world_marker(&raw const marker);
    }
    publish_bus(true, target.hp, target.max_hp, b"LOCKED");
}
