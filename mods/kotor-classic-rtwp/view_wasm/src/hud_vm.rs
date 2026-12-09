//! The HUD values of classic combat, read from the player's `rtwp_hud_sync`
//! row, the local view selection state, and the pause notices.
//!
//! | Bus key | What the HUD shows |
//! | --- | --- |
//! | `queue0`..`queue3` | real KOTOR feat / power / consumable icon for each queued slot |
//! | `queue_count` | how many actions are queued (`0`..`4`) |
//! | `target_slot0`..`target_slot2` | real KOTOR icons for the 3 floating target columns |
//! | `action_slot0`..`action_slot5` | real KOTOR icons for the action bar (K1 0..2, TSL 0..5) |
//! | `soft_lock_col` | active gamepad target column (`"0"`, `"1"`, `"2"`) |
//! | `round` | how much of the current round has passed |
//! | `in_combat` | whether the round bar shows |
//! | `banner` | the pause banner and its reason (all 7 autopause triggers) |

use mod_abi::view::{ViewFrameInfo, frame_flags, host};

use crate::controls;
use crate::icons;

/// The view's component 0, `kjk.kotor.classic_rtwp:rtwp_hud_sync`.
const COMP_HUD: u32 = 0;
const HUD_BYTES: usize = 32;
const QUEUE_KEYS: [&str; 4] = ["queue0", "queue1", "queue2", "queue3"];
const TARGET_SLOT_KEYS: [&str; 3] = ["target_slot0", "target_slot1", "target_slot2"];
const ACTION_SLOT_KEYS: [&str; 6] = [
    "action_slot0",
    "action_slot1",
    "action_slot2",
    "action_slot3",
    "action_slot4",
    "action_slot5",
];

/// `MOD_NOTICE_TAG_PAUSE_REASON`: the host's notice when a mod pauses.
const NOTICE_PAUSE_REASON: u16 = 0xFF03;

/// The reason of the pause that is running, from the last pause notice.
/// The view module keeps its memory between frames.
static mut PAUSE_REASON: Option<u16> = None;

pub fn reset() {
    set_reason(None);
}

pub fn update(frame: &ViewFrameInfo) {
    let row = own_row(frame.own_entity);
    // Bit 2 of `rtwp_hud_sync[1]` is set in KOTOR 2. Without a row the HUD
    // shows KOTOR 2's 6 action bar slots.
    let tsl = row.is_none_or(|r| r[1] & (1 << 2) != 0);
    show_queue(row, frame.view_ms, tsl);
    show_target_and_action_bars(tsl);
    show_banner(frame.flags & frame_flags::PAUSED != 0);
}

/// The player's `rtwp_hud_sync` row, if it has one.
fn own_row(own: u32) -> Option<[u8; HUD_BYTES]> {
    let mut buf = [0u8; 1024];
    let mut row = None;
    host::for_each_component(COMP_HUD, &mut buf, |entity, bytes| {
        if entity == own && bytes.len() >= HUD_BYTES && bytes[0] == 1 {
            let mut copy = [0u8; HUD_BYTES];
            copy.copy_from_slice(&bytes[..HUD_BYTES]);
            row = Some(copy);
        }
    });
    row
}

fn show_queue(row: Option<[u8; HUD_BYTES]>, view_ms: u64, tsl: bool) {
    let row = row.unwrap_or([0; HUD_BYTES]);
    let queued = usize::from(row[2]).min(QUEUE_KEYS.len());
    for (i, key) in QUEUE_KEYS.iter().enumerate() {
        let icon = if i < queued {
            let kind = row[4 + i];
            let slot_row = u16::from_le_bytes([row[8 + i * 2], row[9 + i * 2]]);
            icons::slot_icon(kind, slot_row, tsl)
        } else {
            ""
        };
        host::bus_icon(key, icon);
    }
    host::set_bus_str("queue_count", ["0", "1", "2", "3", "4"][queued]);

    let in_round = row[1] & 1 != 0;
    let round_start = u32::from_le_bytes([row[20], row[21], row[22], row[23]]);
    let round_ms = u16::from_le_bytes([row[24], row[25]]).max(1);
    let passed = if in_round {
        let delta = (view_ms as u32).wrapping_sub(round_start);
        if delta > 0x8000_0000 {
            0
        } else {
            delta.min(u32::from(round_ms))
        }
    } else {
        0
    };
    host::set_bus_ratio("round", passed as f32, f32::from(round_ms));
    host::set_bus_bool("in_combat", in_round || queued > 0);
}

fn show_target_and_action_bars(tsl: bool) {
    for (col, key) in TARGET_SLOT_KEYS.iter().enumerate() {
        host::bus_icon(key, controls::target_slot_icon(col, tsl));
    }
    let col = usize::from(controls::selected_column().min(2));
    host::set_bus_str("soft_lock_col", ["0", "1", "2"][col]);

    // KOTOR 1's action bar has 3 slots (0 to 2), and KOTOR 2's has 6 (0 to 5).
    let bar_slots = if tsl { 6 } else { 3 };
    for (slot, key) in ACTION_SLOT_KEYS.iter().enumerate() {
        let icon = if slot < bar_slots {
            controls::action_slot_icon(slot, tsl)
        } else {
            ""
        };
        host::bus_icon(key, icon);
    }
}

fn show_banner(paused: bool) {
    let mut buf = [0u8; 512];
    host::for_each_notice(&mut buf, |_, tag, payload| {
        if tag == NOTICE_PAUSE_REASON && payload.len() >= 2 {
            set_reason(Some(u16::from_le_bytes([payload[0], payload[1]])));
        }
    });
    if !paused {
        set_reason(None);
        host::set_bus_str("banner", "");
        return;
    }
    host::set_bus_str("banner", banner_text(reason()));
}

/// The banner text for all 7 autopause triggers and manual pause.
/// Matches `text/strings.toml`.
fn banner_text(reason: Option<u16>) -> &'static str {
    match reason {
        Some(1) => "PAUSED: Enemy Sighted",
        Some(2) => "PAUSED: End of Combat Round",
        Some(3) => "PAUSED: Mine Sighted",
        Some(4) => "PAUSED: Party Member Downed",
        Some(5) => "PAUSED: Target Defeated",
        Some(6) => "PAUSED: Weapon Ineffective",
        Some(7) => "PAUSED: Party Member Injured",
        _ => "PAUSED",
    }
}

fn reason() -> Option<u16> {
    // SAFETY: the view module runs on one thread.
    unsafe { (&raw const PAUSE_REASON).read() }
}

fn set_reason(reason: Option<u16>) {
    // SAFETY: the view module runs on one thread.
    unsafe { (&raw mut PAUSE_REASON).write(reason) };
}
