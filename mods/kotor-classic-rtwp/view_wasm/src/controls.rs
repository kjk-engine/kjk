//! Turns pointer clicks, queue-cancel clicks, and gamepad target/cancel inputs
//! into the sim mod's actions.
//!
//! Action bar and floating target menu entries, cycling, and confirmations live
//! in the engine's `KotorHudModel` so mouse and gamepad share one source of
//! truth.
//!
//! All controls here work identically while paused (`RunZeroDt`):
//! - Triggers (`LT`/`RT`) cycle visible living hostile targets (soft-lock).
//! - `B` cancels the top queued action.
//! - Left click on the selected hostile queues a basic attack.
//! - Hovering a detected mine reports it once for Mine Sighted autopause.

use mod_abi::NO_ID;
use mod_abi::kotor_hud;
use mod_abi::view::{
    ViewEntity, ViewFrameInfo, ViewUiEvent, host, pick_kind, pointer_buttons, pointer_flags,
    ui_event_kind,
};

use crate::cursor_pick::{self, Pointer};

/// The sim mod the inputs go to, the first entry of `[view_wasm].targets`.
const SIM_MOD: u32 = 0;

/// View input bitmasks matching `[inputs.*]` `kind = "view"` tags `0`, `1`, `7`.
const BIT_TARGET_PREV: u64 = 1 << 0;
const BIT_TARGET_NEXT: u64 = 1 << 1;
const BIT_CANCEL: u64 = 1 << 7;

/// How many reported mines the view module remembers.
const SEEN_MINES: usize = 16;

/// Persistent view-side gamepad soft-lock and mine-sighting cache.
#[derive(Clone, Copy)]
struct ViewControlState {
    soft_target: u32,
    last_frame_target: u32,
    /// The mines already reported. When it is full, a new mine replaces the
    /// oldest one, so a mine under the cursor is reported once and not on
    /// every frame.
    seen_mines: [u32; SEEN_MINES],
    /// Where the next reported mine goes in `seen_mines`.
    next_mine: usize,
}

impl ViewControlState {
    const fn new() -> Self {
        Self {
            soft_target: NO_ID,
            last_frame_target: NO_ID,
            seen_mines: [NO_ID; SEEN_MINES],
            next_mine: 0,
        }
    }
}

static mut STATE: ViewControlState = ViewControlState::new();

fn state() -> ViewControlState {
    // SAFETY: the view module runs on one thread.
    unsafe { (&raw const STATE).read() }
}

fn set_state(next: ViewControlState) {
    // SAFETY: the view module runs on one thread.
    unsafe { (&raw mut STATE).write(next) };
}

pub fn reset() {
    set_state(ViewControlState::new());
}

/// Current gamepad / HUD soft-lock hostile target ID (or `NO_ID`).
pub fn soft_target() -> u32 {
    state().soft_target
}

pub fn update(frame: &ViewFrameInfo, pointer: Option<&Pointer>) {
    let mut st = state();
    if frame.target_entity != st.last_frame_target {
        st.last_frame_target = frame.target_entity;
        st.soft_target = NO_ID;
    }
    handle_ui_events();
    handle_gamepad_inputs(frame, &mut st);
    handle_pointer(frame, pointer, &mut st);
    set_state(st);
}

/// Processes queue-cancel clicks from the HUD.
fn handle_ui_events() {
    let mut events = [ViewUiEvent::default(); 16];
    let n = host::read_ui_events_into(&mut events);
    for event in &events[..n] {
        let id = event.input_id();
        if event.kind == ui_event_kind::CLICK
            && id == "rtwp_queue_cancel"
            && let Ok(slot) = u8::try_from(event.arg)
        {
            host::send_input(
                SIM_MOD,
                "queue_cancel",
                &kotor_hud::encode_queue_cancel(slot),
            );
        }
    }
}

/// Processes Xbox-style gamepad target cycling (`LT`/`RT`) and cancel (`B`).
fn handle_gamepad_inputs(frame: &ViewFrameInfo, st: &mut ViewControlState) {
    let Some(inp) = host::read_view_inputs_checked() else {
        return;
    };
    let pressed = inp.pressed_mask;
    if pressed == 0 {
        return;
    }
    if pressed & BIT_TARGET_PREV != 0 {
        cycle_hostile_target(frame, st, -1);
    } else if pressed & BIT_TARGET_NEXT != 0 {
        cycle_hostile_target(frame, st, 1);
    }
    if pressed & BIT_CANCEL != 0 {
        host::send_input(SIM_MOD, "queue_cancel", &kotor_hud::encode_queue_cancel(0));
    }
}

/// Processes world pointer picks. It reports each detected mine under the
/// cursor once, for the Mine Sighted pause. A left click on the selected
/// hostile character queues an attack on it. As in KOTOR, a left click on
/// any other object only selects it, and the engine does that.
fn handle_pointer(frame: &ViewFrameInfo, pointer: Option<&Pointer>, st: &mut ViewControlState) {
    let Some(pointer) = pointer else {
        return;
    };
    let Some(pick) = pointer.pick else {
        return;
    };
    if pick.hit_kind == pick_kind::MINE
        && pick.entity_id != NO_ID
        && !st.seen_mines.contains(&pick.entity_id)
    {
        st.seen_mines[st.next_mine] = pick.entity_id;
        st.next_mine = (st.next_mine + 1) % SEEN_MINES;
        host::send_input(SIM_MOD, "mine_sighted", &pick.entity_id.to_le_bytes());
    }
    let state = &pointer.state;
    if !state.pressed(pointer_buttons::LEFT)
        || state.buttons_held & pointer_buttons::RIGHT != 0
        || state.flags & pointer_flags::DRAGGING != 0
    {
        return;
    }
    if cursor_pick::hostile(&pick) && pick.entity_id == frame.target_entity {
        st.soft_target = pick.entity_id;
        host::send_input(
            SIM_MOD,
            "queue_push",
            &kotor_hud::encode_attack(pick.entity_id),
        );
    }
}

/// Whether `entity` is within 24 m and not blocked by a closed door / wall
/// from `own_pos` (when own entity position is available).
fn hostile_visible(own_pos: Option<[f32; 3]>, entity: &ViewEntity) -> bool {
    let Some(from) = own_pos else {
        return true;
    };
    let dx = entity.pos[0] - from[0];
    let dy = entity.pos[1] - from[1];
    let dz = entity.pos[2] - from[2];
    if dx * dx + dy * dy + dz * dz > 24.0 * 24.0 {
        return false;
    }
    let eye = [from[0], from[1], from[2] + 1.5];
    let chest = [entity.pos[0], entity.pos[1], entity.pos[2] + 1.1];
    host::check_los(eye, chest) != mod_abi::view::LosResult::Blocked
}

/// Collects visible living hostile fighter IDs sorted ascending, then steps
/// from the current soft-lock target by `delta` (`-1` or `+1`) and notifies
/// the sim mod with `set_target`. It also tells the sim mod that the player
/// pressed a next or previous target key, for K1's Target Changed pause,
/// whether or not a target was found.
fn cycle_hostile_target(frame: &ViewFrameInfo, st: &mut ViewControlState, delta: i32) {
    host::send_input(SIM_MOD, "target_changed", &[]);
    let own_pos = host::read_entity_by_id_checked(frame.own_entity).map(|e| e.pos);
    let mut ids = [NO_ID; 32];
    let mut len = 0usize;
    let mut buf = [ViewEntity::default(); 16];
    for entity in host::EntitiesIter::new(&mut buf) {
        if entity.is_alive()
            && entity.is_fighter()
            && entity.is_hostile()
            && hostile_visible(own_pos, &entity)
            && len < ids.len()
        {
            ids[len] = entity.id;
            len += 1;
        }
    }
    if len == 0 {
        st.soft_target = NO_ID;
        return;
    }
    // Insertion sort ascending by entity_id for deterministic bumper cycling.
    for i in 1..len {
        let mut j = i;
        while j > 0 && ids[j - 1] > ids[j] {
            ids.swap(j - 1, j);
            j -= 1;
        }
    }
    let cur = if st.soft_target != NO_ID {
        st.soft_target
    } else {
        frame.target_entity
    };
    let next_idx = match ids[..len].iter().position(|&id| id == cur) {
        Some(pos) => (pos as i32 + delta).rem_euclid(len as i32) as usize,
        None if delta < 0 => len - 1,
        None => 0,
    };
    let chosen = ids[next_idx];
    st.soft_target = chosen;
    host::send_input(SIM_MOD, "set_target", &kotor_hud::encode_set_target(chosen));
}
