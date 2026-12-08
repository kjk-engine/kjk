#![no_std]

use core::panic::PanicInfo;

use mod_abi::NO_ID;
use mod_abi::view::{
    LookSteerResult, LosResult, ViewEntity, WorldMarkerBuilder, host, look_steer_flags,
    marker_style,
};

mod_abi::export_view_mod!();

#[panic_handler]
fn panic(_: &PanicInfo) -> ! {
    core::arch::wasm32::unreachable()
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
const PAGE_SCAN: usize = 64;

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

static mut ENTITY_BUF: [ViewEntity; PAGE_SCAN] = [ViewEntity {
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
}; PAGE_SCAN];

#[unsafe(no_mangle)]
pub extern "C" fn kjk_view_init() {
    unsafe {
        let s = &mut *core::ptr::addr_of_mut!(STATE);
        s.target_id = NO_ID;
        s.los_lost_secs = 0.0;
        s.switch_cd_secs = 0.0;
    }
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
    e.id != own_id && e.is_alive() && e.is_hostile() && e.is_targetable() && e.hp > 0
}

fn eye_of(pos: [f32; 3]) -> [f32; 3] {
    [pos[0], pos[1], pos[2] + 1.5]
}

fn aim_of(id: u32, pos: [f32; 3]) -> [f32; 3] {
    host::read_entity_ext_checked(id)
        .map_or([pos[0], pos[1], pos[2] + 1.0], |ext| ext.aim_pos)
}

fn pick_target(own: &ViewEntity, current_id: u32, dir: i32) -> u32 {
    let (sin_y, cos_y) = host::sin_cos_deg(own.yaw);
    let fwd = [cos_y, sin_y];
    let own_eye = eye_of(own.pos);

    let mut best_id = NO_ID;
    let mut best_score = 1e9_f32;
    let mut los_checked = 0usize;

    let buf = unsafe { &mut *core::ptr::addr_of_mut!(ENTITY_BUF) };
    for e in host::EntitiesIter::new(buf) {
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
        let to_yaw = host::atan2_deg(dy, dx);
        let rel = wrap_deg(to_yaw - own.yaw);
        if dir < 0 && rel <= 2.0 {
            continue;
        }
        if dir > 0 && rel >= -2.0 {
            continue;
        }
        let dot = (dx * fwd[0] + dy * fwd[1]) / d;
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
            match host::check_los(own_eye, aim) {
                LosResult::Clear => {}
                LosResult::BudgetExhausted => break,
                LosResult::Blocked | LosResult::Invalid => continue,
            }
        }
        best_score = score;
        best_id = e.id;
    }
    best_id
}

fn publish_bus(locked: bool, hp: i32, max_hp: i32, status: &str) {
    host::set_bus_bool("locked", locked);
    host::set_bus_str("status", status);
    if locked && max_hp > 0 {
        host::set_bus_ratio("target_hp", hp.max(0) as f32, max_hp as f32);
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn kjk_view_frame() {
    let Some(info) = host::read_frame_info_checked() else {
        return;
    };
    let s = unsafe { &mut *core::ptr::addr_of_mut!(STATE) };
    let Some(own_id) = info.own_entity_id() else {
        s.target_id = NO_ID;
        s.los_lost_secs = 0.0;
        publish_bus(false, 0, 1, "UNLOCKED");
        return;
    };
    if info.is_camera_blocked() || !info.look_steer_allowed() {
        s.target_id = NO_ID;
        s.los_lost_secs = 0.0;
        publish_bus(false, 0, 1, "UNLOCKED");
        return;
    }

    let Some(own) = host::read_entity_by_id_checked(own_id).filter(ViewEntity::is_alive) else {
        s.target_id = NO_ID;
        publish_bus(false, 0, 1, "UNLOCKED");
        return;
    };

    let inp = host::read_view_inputs_checked().unwrap_or_default();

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
        publish_bus(false, 0, 1, "UNLOCKED");
        return;
    }

    // Validate currently locked target (alive, visible, in range, LOS).
    let Some(target) =
        host::read_entity_by_id_checked(s.target_id).filter(|t| is_valid_hostile(t, own.id))
    else {
        s.target_id = NO_ID;
        s.los_lost_secs = 0.0;
        publish_bus(false, 0, 1, "TARGET LOST");
        return;
    };

    let aim = aim_of(target.id, target.pos);
    let own_eye = eye_of(own.pos);
    let dist = dist3(own_eye, aim);
    if dist > BREAK_RANGE_M || dist < 0.05 {
        s.target_id = NO_ID;
        s.los_lost_secs = 0.0;
        publish_bus(false, 0, 1, "OUT OF RANGE");
        return;
    }

    match host::check_los(own_eye, aim) {
        LosResult::Clear => {
            s.los_lost_secs = 0.0;
        }
        LosResult::BudgetExhausted => {
            // Preserve current lock without penalizing LOS grace when global budget is saturated.
        }
        LosResult::Blocked | LosResult::Invalid => {
            s.los_lost_secs += dt;
            if s.los_lost_secs >= LOS_GRACE_SECS {
                s.target_id = NO_ID;
                s.los_lost_secs = 0.0;
                publish_bus(false, 0, 1, "NO LINE OF SIGHT");
                return;
            }
        }
    }

    // Compute world yaw and pitch from own eye to target chest (`aim_pos`).
    let dx = aim[0] - own_eye[0];
    let dy = aim[1] - own_eye[1];
    let dz = aim[2] - own_eye[2];
    let horiz = sqrt_approx(dx * dx + dy * dy).max(0.01);
    let yaw_deg = host::atan2_deg(dy, dx);
    // In JA/kjk coordinates, positive pitch looks DOWN, negative looks UP.
    let pitch_deg = (-host::atan2_deg(dz, horiz)).clamp(-55.0, 55.0);

    const STEER_BLEND: f32 = 0.6;
    let marker = WorldMarkerBuilder::new(1, aim)
        .entity(target.id)
        .style(marker_style::DIAMOND)
        .depth_sort(true)
        .color([0.98, 0.76, 0.22, 0.95])
        .size_px(24.0)
        .build();

    if host::steer_look(
        yaw_deg,
        pitch_deg,
        STEER_BLEND,
        look_steer_flags::STEER_PITCH | look_steer_flags::SUPPRESS_LOOK,
    ) == LookSteerResult::Denied
    {
        s.target_id = NO_ID;
        s.los_lost_secs = 0.0;
        publish_bus(false, 0, 1, "UNLOCKED");
        return;
    }
    host::camera_additive([0.0, 0.0, 0.14], [0.0; 3], -3.0, 0.0, 0.0);
    host::draw_world_marker(&marker);
    publish_bus(true, target.hp, target.max_hp, "LOCKED");
}
