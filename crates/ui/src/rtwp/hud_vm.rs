//! The HUD values of classic combat, published onto [`UiDataBus`] from a
//! plain [`HudInput`].
//!
//! | Bus key | What the HUD shows |
//! | --- | --- |
//! | `queue0`..`queue3` | real KOTOR feat, power or consumable icon for each queued slot |
//! | `queue_count` | how many actions are queued (`0`..`4`) |
//! | `round` | how much of the current round has passed |
//! | `in_combat` | whether the round bar shows |
//! | `banner` | the top banner's words as kjk writes them (all 9 autopause triggers and the combat messages) |
//! | `banner_strref` | the same message as a string of the game's `dialog.tlk`, which the HUD shows in its place |
//! | `banner_on` | whether the top banner shows |

use crate::bus::{BusValue, UiDataBus};

use super::icons;

const QUEUE_KEYS: [&str; 4] = ["queue0", "queue1", "queue2", "queue3"];
const DEBUG_KEYS: [&str; 4] = [
    "debug_round_state",
    "debug_active_slot",
    "debug_next_round_ms",
    "debug_blows",
];

/// How long in milliseconds KOTOR shows "Player moving. Cancelling combat actions."
pub const MOVE_CANCELLED_MS: u64 = 3_000;

/// One active or queued action slot displayed in the Classic combat queue.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct QueuedSlot {
    pub kind: u8,
    pub row: u16,
}

/// Plain per-frame values that drive the Classic combat HUD's bus keys.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct HudInput {
    pub view_ms: u64,
    pub tsl: bool,
    pub paused: bool,
    pub pause_reason: Option<u16>,
    pub in_round: bool,
    pub auto_attack: bool,
    pub closing: bool,
    /// View time in milliseconds when walking by hand last emptied the queue.
    pub move_cancelled_at: Option<u64>,
    pub queue_len: u8,
    pub queue: [QueuedSlot; 4],
    pub round_start_ms: u32,
    pub round_ms: u16,
    pub debug_overlay: bool,
    /// True on the frame the debug overlay turns off so its four bus keys clear.
    pub clear_debug: bool,
}

/// The top banner's messages, as strings of each game's `dialog.tlk`.
struct Words {
    paused: u32,
    enemy_sighted: u32,
    mine_sighted: u32,
    target_changed: u32,
    menu_used: u32,
    combat_mode: u32,
    closing: u32,
    moving: u32,
}

/// KOTOR 1 on PC strings in `dialog.tlk`.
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

/// KOTOR 2 on PC strings in `dialog.tlk`.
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

/// Publishes the Classic combat queue, round progress, top banner and optional
/// diagnostic keys onto `bus` under `mod_id`.
pub fn publish(bus: &mut UiDataBus, mod_id: &str, input: &HudInput) {
    show_queue(bus, mod_id, input);
    show_banner(bus, mod_id, input);
    show_debug(bus, mod_id, input);
}

fn show_queue(bus: &mut UiDataBus, mod_id: &str, input: &HudInput) {
    let queued = usize::from(input.queue_len).min(QUEUE_KEYS.len());
    for (i, key) in QUEUE_KEYS.iter().enumerate() {
        let icon = if i < queued {
            let slot = input.queue[i];
            icons::slot_icon(slot.kind, slot.row, input.tsl)
        } else {
            ""
        };
        let value = (!icon.is_empty()).then(|| icon.to_string());
        bus.set_mod(mod_id, key, BusValue::Icon(value));
    }
    bus.set_mod(
        mod_id,
        "queue_count",
        BusValue::Text(["0", "1", "2", "3", "4"][queued].to_string()),
    );

    let round_ms = input.round_ms.max(1);
    let passed = if input.in_round {
        let delta = (input.view_ms as u32).wrapping_sub(input.round_start_ms);
        if delta > 0x8000_0000 {
            0
        } else {
            delta.min(u32::from(round_ms))
        }
    } else {
        0
    };
    bus.set_mod(
        mod_id,
        "round",
        BusValue::Ratio(passed as f32, f32::from(round_ms)),
    );
    bus.set_mod(
        mod_id,
        "in_combat",
        BusValue::Bool(input.in_round || queued > 0),
    );
}

/// Publishes the top banner text, `dialog.tlk` strref and visibility.
///
/// While the game is paused the banner explains why. Otherwise it shows
/// "Player moving. Cancelling combat actions." for 3 seconds after a walk by
/// hand emptied the queue, "Closing to attack range." while the leader runs to
/// its target, and the combat mode message while the leader has a round or an
/// order under way.
fn show_banner(bus: &mut UiDataBus, mod_id: &str, input: &HudInput) {
    let words = if input.tsl { &TSL_WORDS } else { &K1_WORDS };
    let message = if input.paused {
        let reason = input.pause_reason;
        let strref = match reason {
            Some(1) => words.enemy_sighted,
            Some(3) => words.mine_sighted,
            Some(8) => words.target_changed,
            Some(9) => words.menu_used,
            _ => words.paused,
        };
        Some((banner_text(reason), strref))
    } else {
        let in_combat = input.in_round || input.auto_attack || input.queue_len > 0;
        if input
            .move_cancelled_at
            .is_some_and(|at| input.view_ms < at.saturating_add(MOVE_CANCELLED_MS))
        {
            Some(("Player moving. Cancelling combat actions.", words.moving))
        } else if input.closing {
            Some(("Closing to attack range.", words.closing))
        } else if in_combat {
            Some(("Combat mode engaged.", words.combat_mode))
        } else {
            None
        }
    };
    let (text, strref) = message.unwrap_or(("", 0));
    bus.set_mod(mod_id, "banner", BusValue::Text(text.to_string()));
    bus.set_mod(mod_id, "banner_strref", BusValue::Int(i64::from(strref)));
    bus.set_mod(mod_id, "banner_on", BusValue::Bool(message.is_some()));
}

/// The banner text for all 9 autopause triggers and manual pause.
pub fn banner_text(reason: Option<u16>) -> &'static str {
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

/// Publishes internal round and queue diagnostic strings while `debug_overlay`
/// is on, and clears them once when `clear_debug` is set.
fn show_debug(bus: &mut UiDataBus, mod_id: &str, input: &HudInput) {
    if !input.debug_overlay {
        if input.clear_debug {
            for key in DEBUG_KEYS {
                bus.set_mod(mod_id, key, BusValue::Text(String::new()));
            }
        }
        return;
    }
    let queued = usize::from(input.queue_len).min(QUEUE_KEYS.len());
    let state_str = if input.in_round {
        "in_round"
    } else if queued > 0 {
        "queued"
    } else {
        "idle"
    };
    let active_icon = if queued > 0 {
        let slot = input.queue[0];
        icons::slot_icon(slot.kind, slot.row, input.tsl)
    } else {
        "none"
    };
    let values = [
        state_str,
        active_icon,
        if input.in_round { "active" } else { "ready" },
        ["0", "1", "2", "3", "4"][queued],
    ];
    for (key, value) in DEBUG_KEYS.into_iter().zip(values) {
        bus.set_mod(mod_id, key, BusValue::Text(value.to_string()));
    }
}
