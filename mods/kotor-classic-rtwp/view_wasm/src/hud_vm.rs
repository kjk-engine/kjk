//! The HUD values of classic combat, read from the player's `rtwp_hud_sync`
//! row and the pause notices. Action bar and floating target menu entries are
//! published by the engine's `KotorHudModel`.
//!
//! | Bus key | What the HUD shows |
//! | --- | --- |
//! | `queue0`..`queue3` | real KOTOR feat / power / consumable icon for each queued slot |
//! | `queue_count` | how many actions are queued (`0`..`4`) |
//! | `round` | how much of the current round has passed |
//! | `in_combat` | whether the round bar shows |
//! | `banner` | the top banner's words as kjk writes them (all 7 autopause triggers, and the combat messages) |
//! | `banner_strref` | the same message as a string of the game's `dialog.tlk`, which the HUD shows in its place |
//! | `banner_on` | whether the top banner shows |

use mod_abi::view::{ViewFrameInfo, frame_flags, host};

use crate::icons;

/// The view's component 0, `kjk.kotor.classic_rtwp:rtwp_hud_sync`.
const COMP_HUD: u32 = 0;
const HUD_BYTES: usize = 32;
const QUEUE_KEYS: [&str; 4] = ["queue0", "queue1", "queue2", "queue3"];

/// `MOD_NOTICE_TAG_PAUSE_REASON`: the host's notice when a mod pauses.
const NOTICE_PAUSE_REASON: u16 = 0xFF03;

/// The reason of the pause that is running, from the last pause notice.
/// The view module keeps its memory between frames.
static mut PAUSE_REASON: Option<u16> = None;
/// When (view time, ms) the player's walk by hand last emptied the queue,
/// while the row still says so.
static mut MOVE_CANCELLED_AT: Option<u64> = None;

/// How long (ms) KOTOR shows "Player moving. Cancelling combat actions."
const MOVE_CANCELLED_MS: u64 = 3_000;

/// The top banner's messages, as strings of each game's `dialog.tlk`.
struct Words {
    paused: u32,
    enemy_sighted: u32,
    mine_sighted: u32,
    /// "Target Changed" and "Menu Used", the same strings in both games.
    target_changed: u32,
    menu_used: u32,
    combat_mode: u32,
    closing: u32,
    moving: u32,
}

/// KOTOR on PC: "COMBAT MODE engaged. Press the Disengage button to
/// cancel." and the mouse player's "ENEMY SIGHTED!" text.
const K1_WORDS: Words = Words {
    paused: 1508,
    enemy_sighted: 48385,
    mine_sighted: 49118,
    target_changed: 42481,
    menu_used: 42482,
    combat_mode: 48208,
    closing: 42477,
    moving: 42476,
};

/// KOTOR 2 on PC: "Combat mode engaged." and its own sighted texts.
const TSL_WORDS: Words = Words {
    paused: 1508,
    enemy_sighted: 48732,
    mine_sighted: 48735,
    target_changed: 42481,
    menu_used: 42482,
    combat_mode: 111303,
    closing: 42477,
    moving: 42476,
};
static mut DEBUG_PUBLISHED: bool = false;

pub fn reset() {
    set_reason(None);
    set_move_cancelled_at(None);
    set_debug_published(false);
}

pub fn update(frame: &ViewFrameInfo, row: Option<[u8; HUD_BYTES]>, tsl: bool) {
    show_queue(row, frame.view_ms, tsl);
    show_banner(
        frame.flags & frame_flags::PAUSED != 0,
        row,
        frame.view_ms,
        tsl,
    );
    show_debug(frame.flags & frame_flags::DEBUG_OVERLAY != 0, row, tsl);
}

/// The player's `rtwp_hud_sync` row, if it has one.
pub fn own_row(own: u32) -> Option<[u8; HUD_BYTES]> {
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

/// The top banner, as KOTOR shows it. While the game is paused it shows
/// why. Otherwise it shows the player's leader in combat: "Player moving.
/// Cancelling combat actions." for 3 seconds after a walk by hand emptied
/// the queue, "Closing to attack range." while the leader runs to its
/// target, and the combat mode message while the leader has a round or an
/// order under way. KOTOR keeps that message up until the fight ends.
fn show_banner(paused: bool, row: Option<[u8; HUD_BYTES]>, view_ms: u64, tsl: bool) {
    let mut buf = [0u8; 512];
    host::for_each_notice(&mut buf, |_, tag, payload| {
        if tag == NOTICE_PAUSE_REASON && payload.len() >= 2 {
            set_reason(Some(u16::from_le_bytes([payload[0], payload[1]])));
        }
    });
    let words = if tsl { &TSL_WORDS } else { &K1_WORDS };
    let row = row.unwrap_or([0; HUD_BYTES]);
    let bits = row[1];
    let move_cancelled = bits & (1 << 4) != 0;
    let cancelled_at = match (move_cancelled, move_cancelled_at()) {
        (false, _) => None,
        (true, None) => Some(view_ms),
        (true, at) => at,
    };
    set_move_cancelled_at(cancelled_at);
    let message = if paused {
        let reason = reason();
        let strref = match reason {
            Some(1) => words.enemy_sighted,
            Some(3) => words.mine_sighted,
            Some(8) => words.target_changed,
            Some(9) => words.menu_used,
            _ => words.paused,
        };
        Some((banner_text(reason), strref))
    } else {
        set_reason(None);
        let in_combat = bits & 0b11 != 0 || row[2] > 0;
        if cancelled_at.is_some_and(|at| view_ms < at + MOVE_CANCELLED_MS) {
            Some(("Player moving. Cancelling combat actions.", words.moving))
        } else if bits & (1 << 3) != 0 {
            Some(("Closing to attack range.", words.closing))
        } else if in_combat {
            Some(("Combat mode engaged.", words.combat_mode))
        } else {
            None
        }
    };
    let (text, strref) = message.unwrap_or(("", 0));
    host::set_bus_str("banner", text);
    host::set_bus_i64("banner_strref", i64::from(strref));
    host::set_bus_bool("banner_on", message.is_some());
}

/// The banner text for all 9 autopause triggers and manual pause.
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
        Some(8) => "PAUSED: Target Changed",
        Some(9) => "PAUSED: Menu Used",
        _ => "PAUSED",
    }
}

fn move_cancelled_at() -> Option<u64> {
    // SAFETY: the view module runs on one thread.
    unsafe { (&raw const MOVE_CANCELLED_AT).read() }
}

fn set_move_cancelled_at(at: Option<u64>) {
    // SAFETY: the view module runs on one thread.
    unsafe { (&raw mut MOVE_CANCELLED_AT).write(at) };
}

fn reason() -> Option<u16> {
    // SAFETY: the view module runs on one thread.
    unsafe { (&raw const PAUSE_REASON).read() }
}

fn set_reason(reason: Option<u16>) {
    // SAFETY: the view module runs on one thread.
    unsafe { (&raw mut PAUSE_REASON).write(reason) };
}

fn debug_published() -> bool {
    // SAFETY: the view module runs on one thread.
    unsafe { (&raw const DEBUG_PUBLISHED).read() }
}

fn set_debug_published(on: bool) {
    // SAFETY: the view module runs on one thread.
    unsafe { (&raw mut DEBUG_PUBLISHED).write(on) };
}

/// Publishes internal round/queue diagnostic strings only while the host sets
/// `frame_flags::DEBUG_OVERLAY`, clearing them once when the overlay turns off.
fn show_debug(on: bool, row: Option<[u8; HUD_BYTES]>, tsl: bool) {
    if !on {
        if debug_published() {
            host::set_bus_str("debug_round_state", "");
            host::set_bus_str("debug_active_slot", "");
            host::set_bus_str("debug_next_round_ms", "");
            host::set_bus_str("debug_blows", "");
            set_debug_published(false);
        }
        return;
    }
    set_debug_published(true);
    let r = row.unwrap_or([0; HUD_BYTES]);
    let in_round = r[1] & 1 != 0;
    let queued = usize::from(r[2]).min(4);
    let state_str = if in_round {
        "in_round"
    } else if queued > 0 {
        "queued"
    } else {
        "idle"
    };
    let active_icon = if queued > 0 {
        let kind = r[4];
        let slot_row = u16::from_le_bytes([r[8], r[9]]);
        icons::slot_icon(kind, slot_row, tsl)
    } else {
        "none"
    };
    host::set_bus_str("debug_round_state", state_str);
    host::set_bus_str("debug_active_slot", active_icon);
    host::set_bus_str(
        "debug_next_round_ms",
        if in_round { "active" } else { "ready" },
    );
    host::set_bus_str("debug_blows", ["0", "1", "2", "3", "4"][queued]);
}
