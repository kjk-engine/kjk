//! The HUD values of classic combat, read from the player's `rtwp_hud_sync`
//! row and from the pause notices.
//!
//! | Bus key | What the HUD shows |
//! | --- | --- |
//! | `queue0` to `queue3` | the picture of each queued action |
//! | `queue_count` | how many actions are queued |
//! | `round` | how much of the current round has passed |
//! | `in_combat` | whether the round bar shows |
//! | `banner` | the pause banner and its reason |
//!
//! The queue pictures are KOTOR's cursor pictures for now: a sword for an
//! attack or a feat, a hand for a Force power or an item, an arrow for a
//! move and a selection mark for a weapon swap.

use mod_abi::view::{ViewFrameInfo, cursor_icon, frame_flags, host};

/// The view's component 0, `kjk.kotor.classic_rtwp:rtwp_hud_sync`.
const COMP_HUD: u32 = 0;
const HUD_BYTES: usize = 32;
const QUEUE_KEYS: [&str; 4] = ["queue0", "queue1", "queue2", "queue3"];

/// `MOD_NOTICE_TAG_PAUSE_REASON`: the host's notice when a mod pauses.
const NOTICE_PAUSE_REASON: u16 = 0xFF03;

/// The reason of the pause that is running, from the last pause notice.
/// The view module keeps its memory between frames.
static mut PAUSE_REASON: Option<u16> = None;

pub fn reset() {
    set_reason(None);
}

pub fn update(frame: &ViewFrameInfo) {
    show_queue(own_row(frame.own_entity), frame.view_ms);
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

fn show_queue(row: Option<[u8; HUD_BYTES]>, view_ms: u64) {
    let row = row.unwrap_or([0; HUD_BYTES]);
    let queued = usize::from(row[2]).min(QUEUE_KEYS.len());
    for (i, key) in QUEUE_KEYS.iter().enumerate() {
        let icon = if i < queued { icon_of(row[4 + i]) } else { "" };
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

/// The picture of a queue slot of `kind` (the sim module's `kind` codes).
fn icon_of(kind: u8) -> &'static str {
    match kind {
        1 | 2 => cursor_icon::ATTACK,
        3 | 4 => cursor_icon::USE,
        5 => cursor_icon::DEFAULT,
        6 => cursor_icon::SELECT,
        _ => "",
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

/// The banner of each pause reason. The text is the same as in
/// `text/strings.toml`.
fn banner_text(reason: Option<u16>) -> &'static str {
    match reason {
        Some(1) => "PAUSED: Enemy Sighted",
        Some(2) => "PAUSED: End of Combat Round",
        Some(4) => "PAUSED: Party Member Downed",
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
