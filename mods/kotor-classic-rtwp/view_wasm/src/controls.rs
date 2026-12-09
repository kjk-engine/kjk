//! Turns the player's clicks into the mod's inputs.
//!
//! A left click on a hostile character queues an attack on it, and a left
//! click on ground a character can walk on walks the leader there. A click
//! on a queue slot of the HUD cancels the action in that slot. The right
//! mouse button turns the camera, so it gives no orders.

use mod_abi::view::{
    ViewFrameInfo, ViewUiEvent, host, pick_kind, pointer_buttons, pointer_flags, ui_event_kind,
};

use crate::cursor_pick::{self, Pointer};

/// The sim mod the inputs go to, the first entry of `[view_wasm].targets`.
const SIM_MOD: u32 = 0;

/// The queue slot kind of an attack (the sim module's `kind::ATTACK`).
const KIND_ATTACK: u8 = 1;

pub fn update(frame: &ViewFrameInfo, pointer: Option<&Pointer>) {
    cancel_clicked_slots();
    let Some(pointer) = pointer else {
        return;
    };
    let state = &pointer.state;
    if !state.pressed(pointer_buttons::LEFT) || state.flags & pointer_flags::DRAGGING != 0 {
        return;
    }
    let Some(pick) = pointer.pick else {
        return;
    };
    if cursor_pick::hostile(&pick) {
        host::send_input(SIM_MOD, "queue_push", &attack(pick.entity_id));
    } else if frame.click_to_move() && pick.hit_kind == pick_kind::GROUND && pick.walkable != 0 {
        host::send_input(SIM_MOD, "click_move", &point(pick.world_pos));
    }
}

/// The `queue_push` payload of an attack on `target`: kind, flags, row,
/// target and a point that an attack does not use.
fn attack(target: u32) -> [u8; 20] {
    let mut payload = [0u8; 20];
    payload[0] = KIND_ATTACK;
    payload[4..8].copy_from_slice(&target.to_le_bytes());
    payload
}

/// The `click_move` payload: the point in metres.
fn point(pos: [f32; 3]) -> [u8; 12] {
    let mut payload = [0u8; 12];
    for (chunk, axis) in payload.as_chunks_mut::<4>().0.iter_mut().zip(pos) {
        chunk.copy_from_slice(&axis.to_le_bytes());
    }
    payload
}

/// Sends `queue_cancel` for each queue slot of the HUD the player clicked.
fn cancel_clicked_slots() {
    let mut events = [ViewUiEvent::default(); 16];
    let n = host::read_ui_events_into(&mut events);
    for event in &events[..n] {
        if event.kind == ui_event_kind::CLICK
            && event.input_id() == "rtwp_queue_cancel"
            && let Ok(slot) = u8::try_from(event.arg)
        {
            host::send_input(SIM_MOD, "queue_cancel", &[slot]);
        }
    }
}
