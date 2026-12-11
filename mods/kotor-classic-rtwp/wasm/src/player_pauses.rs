//! The Target Changed and Menu Used pauses. The player's own input starts
//! both of them, so the game and the view module send each one to this
//! module as an input.
//!
//! K1 pauses with Target Changed when the player presses the next target or
//! the previous target key while the player's character is in combat. The
//! pause is on by default. It fires on the key press, whether or not another
//! target was found.
//!
//! K1 pauses with Menu Used when the player presses an up or down arrow of
//! a column of the target menu or a slot of the action bar. K1 shows these
//! arrows only when the column or slot has at least two entries, so each
//! press shows another entry. kjk also lets the player scroll with the mouse
//! wheel and the gamepad, and sends the pause's input only when the column
//! or slot shows another entry. The pause fires in and out of combat. It is
//! off by default.
//!
//! In K1 a door action holds back these two pauses as it holds back the
//! Enemy Sighted pause (`sighted.rs`).

use mod_abi::ActionCtx;
use mod_abi::sim_v7::combatant_flags;

use crate::host;
use crate::sighted;

/// The pause reasons that the view module shows as K1's banners.
pub const TARGET_CHANGED: u16 = 8;
pub const MENU_USED: u16 = 9;

/// The `tag` of each input in `mod.toml`.
mod tag {
    pub const TARGET_CHANGED: u16 = 12;
    pub const MENU_USED: u16 = 13;
}

/// Runs the input `ctx.tag` when it is one of the two pauses' inputs.
/// Returns false for any other input.
pub fn run(ctx: &ActionCtx) -> bool {
    let (reason, setting, default) = match ctx.tag {
        tag::TARGET_CHANGED => (TARGET_CHANGED, "autopause_target_changed", true),
        tag::MENU_USED => (MENU_USED, "autopause_menu_used", false),
        _ => return false,
    };
    if crate::mode_active_actor(ctx.actor).is_none() || !host::setting_bool(setting, default) {
        return true;
    }
    let mut list = [(mod_abi::NO_ID, 0); crate::MOST_COMBATANTS];
    let others = crate::combatants(&mut list);
    // K1 asks whether the character that the player controls is in combat.
    // Here that is the character who pressed the key.
    let in_combat = (others.iter())
        .any(|&(id, side)| id == ctx.actor && side & combatant_flags::IN_COMBAT != 0);
    if reason == MENU_USED || in_combat {
        sighted::input_pause(ctx.now_ms, others, reason);
    }
    true
}
