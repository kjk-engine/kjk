//! Turns pointer clicks, HUD slot events (left/right click, wheel, up/down
//! arrows), and Xbox-style gamepad inputs into the sim mod's actions.
//!
//! All combat planning controls work identically while paused (`RunZeroDt`):
//! - Bumpers (`LB`/`RB`) cycle visible living hostile targets (soft-lock).
//! - D-pad Left/Right selects between the 3 target columns (Attacks/Feats,
//!   Offensive Powers, Consumables/Grenades).
//! - D-pad Up/Down cycles the ability within the selected column.
//! - `A` queues the selected column action onto the soft-locked target.
//! - `B` cancels the top queued action.

use mod_abi::NO_ID;
use mod_abi::view::{
    ViewEntity, ViewFrameInfo, ViewUiEvent, host, pick_kind, pointer_buttons, pointer_flags,
    ui_event_kind,
};

use crate::cursor_pick::{self, Pointer};
use crate::icons::{self, slot_kind};

/// The sim mod the inputs go to, the first entry of `[view_wasm].targets`.
const SIM_MOD: u32 = 0;

/// View input bitmasks matching `[inputs.*]` `kind = "view"` tags `0..=7`.
const BIT_TARGET_PREV: u64 = 1 << 0;
const BIT_TARGET_NEXT: u64 = 1 << 1;
const BIT_SLOT_LEFT: u64 = 1 << 2;
const BIT_SLOT_RIGHT: u64 = 1 << 3;
const BIT_SLOT_UP: u64 = 1 << 4;
const BIT_SLOT_DOWN: u64 = 1 << 5;
const BIT_QUEUE: u64 = 1 << 6;
const BIT_CANCEL: u64 = 1 << 7;

/// One ability entry in a target column or action bar slot.
#[derive(Clone, Copy)]
pub struct SlotEntry {
    pub kind: u8,
    pub row: u16,
}

/// Target Column 0: Weapon Attacks & Combat Feats.
const TARGET_COL_0: &[SlotEntry] = &[
    SlotEntry {
        kind: slot_kind::ATTACK,
        row: 0,
    },
    SlotEntry {
        kind: slot_kind::FEAT,
        row: 11, // Flurry
    },
    SlotEntry {
        kind: slot_kind::FEAT,
        row: 28, // Power Attack
    },
    SlotEntry {
        kind: slot_kind::FEAT,
        row: 8, // Critical Strike
    },
];

/// Target Column 1: Offensive Force Powers.
const TARGET_COL_1: &[SlotEntry] = &[
    SlotEntry {
        kind: slot_kind::POWER,
        row: 23, // Force Push
    },
    SlotEntry {
        kind: slot_kind::POWER,
        row: 35, // Force Lightning
    },
    SlotEntry {
        kind: slot_kind::POWER,
        row: 9, // Force Choke
    },
    SlotEntry {
        kind: slot_kind::POWER,
        row: 46, // Force Stun
    },
];

/// Target Column 2: Grenades & Utility Combat Items.
const TARGET_COL_2: &[SlotEntry] = &[
    SlotEntry {
        kind: slot_kind::ITEM,
        row: 4, // Grenade
    },
    SlotEntry {
        kind: slot_kind::ITEM,
        row: 1, // Medpac
    },
    SlotEntry {
        kind: slot_kind::ITEM,
        row: 3, // Energy Shield
    },
];

/// Action Bar Slot 0: Self / Friendly Force Powers (K1 & TSL).
const ACTION_SLOT_0: &[SlotEntry] = &[
    SlotEntry {
        kind: slot_kind::POWER,
        row: 28, // Heal
    },
    SlotEntry {
        kind: slot_kind::POWER,
        row: 22, // Force Valor
    },
    SlotEntry {
        kind: slot_kind::POWER,
        row: 34, // Knight Speed
    },
    SlotEntry {
        kind: slot_kind::POWER,
        row: 18, // Force Aura
    },
];

/// Action Bar Slot 1: Medical / Repair Kits (K1 & TSL).
const ACTION_SLOT_1: &[SlotEntry] = &[
    SlotEntry {
        kind: slot_kind::ITEM,
        row: 1, // Medpac
    },
    SlotEntry {
        kind: slot_kind::ITEM,
        row: 5, // Repair Kit
    },
];

/// Action Bar Slot 2: Stims / Shields / Antidotes (K1 slot 2; TSL stims).
const ACTION_SLOT_2: &[SlotEntry] = &[
    SlotEntry {
        kind: slot_kind::ITEM,
        row: 2, // Stim
    },
    SlotEntry {
        kind: slot_kind::ITEM,
        row: 3, // Energy Shield
    },
    SlotEntry {
        kind: slot_kind::ITEM,
        row: 6, // Antidote
    },
];

/// Action Bar Slot 3 (TSL): Energy Shields.
const ACTION_SLOT_3: &[SlotEntry] = &[SlotEntry {
    kind: slot_kind::ITEM,
    row: 3,
}];

/// Action Bar Slot 4 (TSL): Grenades / Mines.
const ACTION_SLOT_4: &[SlotEntry] = &[SlotEntry {
    kind: slot_kind::ITEM,
    row: 4,
}];

/// Action Bar Slot 5 (TSL): Lightsaber & Force Forms.
const ACTION_SLOT_5: &[SlotEntry] = &[
    SlotEntry {
        kind: slot_kind::POWER,
        row: 258, // Shii-Cho
    },
    SlotEntry {
        kind: slot_kind::POWER,
        row: 259, // Makashi
    },
    SlotEntry {
        kind: slot_kind::POWER,
        row: 260, // Soresu
    },
    SlotEntry {
        kind: slot_kind::POWER,
        row: 261, // Ataru
    },
    SlotEntry {
        kind: slot_kind::POWER,
        row: 262, // Shien
    },
    SlotEntry {
        kind: slot_kind::POWER,
        row: 263, // Niman
    },
    SlotEntry {
        kind: slot_kind::POWER,
        row: 264, // Juyo
    },
    SlotEntry {
        kind: slot_kind::POWER,
        row: 265, // Force Channel
    },
    SlotEntry {
        kind: slot_kind::POWER,
        row: 266, // Force Potency
    },
    SlotEntry {
        kind: slot_kind::POWER,
        row: 267, // Force Affinity
    },
    SlotEntry {
        kind: slot_kind::POWER,
        row: 268, // Force Mastery
    },
];

pub fn target_col_entries(col: usize) -> &'static [SlotEntry] {
    match col {
        0 => TARGET_COL_0,
        1 => TARGET_COL_1,
        _ => TARGET_COL_2,
    }
}

pub fn action_slot_entries(slot: usize) -> &'static [SlotEntry] {
    match slot {
        0 => ACTION_SLOT_0,
        1 => ACTION_SLOT_1,
        2 => ACTION_SLOT_2,
        3 => ACTION_SLOT_3,
        4 => ACTION_SLOT_4,
        _ => ACTION_SLOT_5,
    }
}

/// How many reported mines the view module remembers.
const SEEN_MINES: usize = 16;

/// Persistent view-side selection, gamepad soft-lock, and mine-sighting cache.
#[derive(Clone, Copy)]
struct ViewControlState {
    soft_target: u32,
    selected_col: u8,
    target_idx: [u8; 3],
    action_idx: [u8; 6],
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
            selected_col: 0,
            target_idx: [0; 3],
            action_idx: [0; 6],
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

/// Currently selected target carousel column (`0..=2`).
pub fn selected_column() -> u8 {
    state().selected_col
}

/// Currently selected ability entry in target column `col` (`0..=2`).
pub fn target_entry(col: usize) -> SlotEntry {
    let entries = target_col_entries(col);
    let idx = usize::from(state().target_idx[col.min(2)]) % entries.len();
    entries[idx]
}

/// Currently selected ability entry in action bar slot `slot` (`0..=5`).
pub fn action_entry(slot: usize) -> SlotEntry {
    let entries = action_slot_entries(slot);
    let idx = usize::from(state().action_idx[slot.min(5)]) % entries.len();
    entries[idx]
}

/// The icon of the selected entry of target column `col` (`0..=2`).
pub fn target_slot_icon(col: usize, tsl: bool) -> &'static str {
    let entry = target_entry(col);
    icons::slot_icon(entry.kind, entry.row, tsl)
}

/// The icon of the selected entry of action bar slot `slot` (`0..=5`).
pub fn action_slot_icon(slot: usize, tsl: bool) -> &'static str {
    let entry = action_entry(slot);
    icons::slot_icon(entry.kind, entry.row, tsl)
}

pub fn update(frame: &ViewFrameInfo, pointer: Option<&Pointer>) {
    let mut st = state();
    handle_ui_events(frame, &mut st);
    handle_gamepad_inputs(frame, &mut st);
    handle_pointer(frame, pointer, &mut st);
    set_state(st);
}

fn cycle_index(cur: u8, len: usize, delta: i32) -> u8 {
    if len == 0 {
        return 0;
    }
    let len = len as i32;
    ((i32::from(cur) + delta).rem_euclid(len)) as u8
}

/// Processes HUD clicks, right-clicks, and scroll-wheel events.
fn handle_ui_events(frame: &ViewFrameInfo, st: &mut ViewControlState) {
    let mut events = [ViewUiEvent::default(); 16];
    let n = host::read_ui_events_into(&mut events);
    for event in &events[..n] {
        let id = event.input_id();
        match (event.kind, id) {
            (ui_event_kind::CLICK, "rtwp_queue_cancel") => {
                if let Ok(slot) = u8::try_from(event.arg) {
                    host::send_input(SIM_MOD, "queue_cancel", &[slot]);
                }
            }
            (ui_event_kind::CLICK, "rtwp_target_slot") => {
                if let Ok(col) = usize::try_from(event.arg)
                    && col < 3
                {
                    st.selected_col = col as u8;
                    let target = resolve_target(frame, st);
                    if target != NO_ID {
                        let entries = target_col_entries(col);
                        let entry = entries[usize::from(st.target_idx[col]) % entries.len()];
                        send_slot_entry(entry, target);
                    }
                }
            }
            (ui_event_kind::RIGHT_CLICK | ui_event_kind::WHEEL_DOWN, "rtwp_target_slot")
            | (ui_event_kind::CLICK, "rtwp_target_down") => {
                if let Ok(col) = usize::try_from(event.arg)
                    && col < 3
                {
                    st.target_idx[col] =
                        cycle_index(st.target_idx[col], target_col_entries(col).len(), 1);
                }
            }
            (ui_event_kind::WHEEL_UP, "rtwp_target_slot")
            | (ui_event_kind::CLICK, "rtwp_target_up") => {
                if let Ok(col) = usize::try_from(event.arg)
                    && col < 3
                {
                    st.target_idx[col] =
                        cycle_index(st.target_idx[col], target_col_entries(col).len(), -1);
                }
            }
            (ui_event_kind::CLICK, "rtwp_action_slot") => {
                if let Ok(slot) = usize::try_from(event.arg)
                    && slot < 6
                {
                    let entries = action_slot_entries(slot);
                    let entry = entries[usize::from(st.action_idx[slot]) % entries.len()];
                    let target = if entry.kind == slot_kind::ITEM && entry.row == 4 {
                        resolve_target(frame, st)
                    } else {
                        frame.own_entity
                    };
                    send_slot_entry(entry, target);
                }
            }
            (ui_event_kind::RIGHT_CLICK | ui_event_kind::WHEEL_DOWN, "rtwp_action_slot")
            | (ui_event_kind::CLICK, "rtwp_action_down") => {
                if let Ok(slot) = usize::try_from(event.arg)
                    && slot < 6
                {
                    st.action_idx[slot] =
                        cycle_index(st.action_idx[slot], action_slot_entries(slot).len(), 1);
                }
            }
            (ui_event_kind::WHEEL_UP, "rtwp_action_slot")
            | (ui_event_kind::CLICK, "rtwp_action_up") => {
                if let Ok(slot) = usize::try_from(event.arg)
                    && slot < 6
                {
                    st.action_idx[slot] =
                        cycle_index(st.action_idx[slot], action_slot_entries(slot).len(), -1);
                }
            }
            _ => {}
        }
    }
}

/// Processes Xbox-style gamepad combat inputs (`LB`/`RB` target cycle, D-pad
/// column & ability cycle, `A` queue, `B` cancel — all pause-safe).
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
    if pressed & BIT_SLOT_LEFT != 0 {
        st.selected_col = cycle_index(st.selected_col, 3, -1);
    } else if pressed & BIT_SLOT_RIGHT != 0 {
        st.selected_col = cycle_index(st.selected_col, 3, 1);
    }
    let col = usize::from(st.selected_col.min(2));
    if pressed & BIT_SLOT_UP != 0 {
        st.target_idx[col] = cycle_index(st.target_idx[col], target_col_entries(col).len(), -1);
    } else if pressed & BIT_SLOT_DOWN != 0 {
        st.target_idx[col] = cycle_index(st.target_idx[col], target_col_entries(col).len(), 1);
    }
    if pressed & BIT_QUEUE != 0 {
        let target = resolve_target(frame, st);
        if target != NO_ID {
            let entries = target_col_entries(col);
            let entry = entries[usize::from(st.target_idx[col]) % entries.len()];
            send_slot_entry(entry, target);
        }
    }
    if pressed & BIT_CANCEL != 0 {
        host::send_input(SIM_MOD, "queue_cancel", &[0]);
    }
}

/// Processes world pointer picks: left-click attack / click-to-move, and
/// Mine Sighted reporting when a detected mine is spotted.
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
    if !state.pressed(pointer_buttons::LEFT) || state.flags & pointer_flags::DRAGGING != 0 {
        return;
    }
    if cursor_pick::hostile(&pick) {
        st.soft_target = pick.entity_id;
        host::send_input(SIM_MOD, "queue_push", &attack(pick.entity_id));
    } else if frame.click_to_move() && pick.hit_kind == pick_kind::GROUND && pick.walkable != 0 {
        host::send_input(SIM_MOD, "click_move", &point(pick.world_pos));
    }
}

/// Collects visible living hostile fighter IDs sorted ascending, then steps
/// from the current soft-lock target by `delta` (`-1` or `+1`) and notifies
/// the sim mod with `set_target`.
fn cycle_hostile_target(frame: &ViewFrameInfo, st: &mut ViewControlState, delta: i32) {
    let mut ids = [NO_ID; 32];
    let mut len = 0usize;
    let mut buf = [ViewEntity::default(); 16];
    for entity in host::EntitiesIter::new(&mut buf) {
        if entity.is_alive() && entity.is_fighter() && entity.is_hostile() && len < ids.len() {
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
    host::send_input(SIM_MOD, "set_target", &chosen.to_le_bytes());
}

/// Resolves the best active hostile target: soft-lock target (if still alive),
/// else `frame.target_entity`, else first visible living hostile.
fn resolve_target(frame: &ViewFrameInfo, st: &mut ViewControlState) -> u32 {
    if st.soft_target != NO_ID
        && host::read_entity_by_id_checked(st.soft_target)
            .is_some_and(|e| e.is_alive() && e.is_hostile())
    {
        return st.soft_target;
    }
    if frame.target_entity != NO_ID
        && host::read_entity_by_id_checked(frame.target_entity)
            .is_some_and(|e| e.is_alive() && e.is_hostile())
    {
        st.soft_target = frame.target_entity;
        return frame.target_entity;
    }
    let mut buf = [ViewEntity::default(); 16];
    for entity in host::EntitiesIter::new(&mut buf) {
        if entity.is_alive() && entity.is_fighter() && entity.is_hostile() {
            st.soft_target = entity.id;
            return entity.id;
        }
    }
    NO_ID
}

fn send_slot_entry(entry: SlotEntry, target: u32) {
    match entry.kind {
        slot_kind::ATTACK => {
            host::send_input(SIM_MOD, "queue_push", &attack(target));
        }
        slot_kind::FEAT => {
            let mut payload = [0u8; 6];
            payload[0..2].copy_from_slice(&entry.row.to_le_bytes());
            payload[2..6].copy_from_slice(&target.to_le_bytes());
            host::send_input(SIM_MOD, "use_feat", &payload);
        }
        slot_kind::POWER => {
            let mut payload = [0u8; 18];
            payload[0..2].copy_from_slice(&entry.row.to_le_bytes());
            payload[2..6].copy_from_slice(&target.to_le_bytes());
            host::send_input(SIM_MOD, "use_power", &payload);
        }
        slot_kind::ITEM => {
            let mut payload = [0u8; 6];
            payload[0] = entry.row as u8;
            payload[1] = 0; // Action bar / target block item consumes the round.
            payload[2..6].copy_from_slice(&target.to_le_bytes());
            host::send_input(SIM_MOD, "use_consumable", &payload);
        }
        _ => {}
    }
}

/// The `queue_push` payload of an attack on `target`: kind, flags, row,
/// target and a point that an attack does not use.
fn attack(target: u32) -> [u8; 20] {
    let mut payload = [0u8; 20];
    payload[0] = slot_kind::ATTACK;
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
