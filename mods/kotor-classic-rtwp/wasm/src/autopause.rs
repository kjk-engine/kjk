//! The automatic pauses of classic combat (spec section 6).
//!
//! This version has three of the seven triggers: Enemy Sighted, End of
//! Combat Round and Party Member Downed. When several fire in the same
//! step, the game pauses once, for the one that matters most.
//!
//! The reason tag of each pause reaches the view module in the host's pause
//! notice, and the view module shows its banner.

use mod_abi::sim_v7::{SimCmdRequestPause, pause_flags, sim_cmd};

use crate::host;

pub const ENEMY_SIGHTED: u16 = 1;
pub const ROUND_END: u16 = 2;
pub const PARTY_DOWN: u16 = 4;
/// The player pressed the pause key.
pub const MANUAL: u16 = 100;

/// Which pause wins when several fire in one step: Party Member Downed,
/// then Enemy Sighted, then End of Combat Round.
fn priority(reason: u16) -> u8 {
    match reason {
        PARTY_DOWN => 3,
        ENEMY_SIGHTED => 2,
        ROUND_END => 1,
        _ => 0,
    }
}

/// The pause that the step asks for, if any.
#[derive(Default)]
pub struct Pending(Option<u16>);

impl Pending {
    pub fn raise(&mut self, reason: u16) {
        if self.0.is_none_or(|old| priority(reason) > priority(old)) {
            self.0 = Some(reason);
        }
    }

    /// Asks the host for the pause that matters most.
    pub fn emit(self) {
        if let Some(reason) = self.0 {
            request(reason, 0);
        }
    }
}

/// Emits `RequestPause` with `reason` and `flags`.
pub fn request(reason: u16, flags: u16) -> i32 {
    host::emit(&SimCmdRequestPause {
        kind: sim_cmd::REQUEST_PAUSE,
        flags,
        reason_tag: reason,
        caller_seat: u8::MAX,
        pad: 0,
    })
}

/// Ends any pause. The player's pause key ends a pause that a player or an
/// automatic trigger started.
pub fn resume() -> i32 {
    request(0, pause_flags::RESUME | pause_flags::FORCE)
}

/// The settings that turn each trigger on.
pub struct Triggers {
    pub enemy_sighted: bool,
    pub round_end: bool,
    pub party_down: bool,
}

impl Triggers {
    pub fn read() -> Self {
        Triggers {
            enemy_sighted: host::setting_bool("autopause_enemy_sighted", true),
            round_end: host::setting_bool("autopause_round_end", false),
            party_down: host::setting_bool("autopause_party_down", true),
        }
    }
}
