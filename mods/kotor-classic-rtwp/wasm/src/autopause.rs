//! All 7 KOTOR automatic pause triggers (spec section 6):
//! 1. Enemy Sighted (default ON)
//! 2. Party Member Downed (default ON)
//! 3. End of Combat Round (default OFF)
//! 4. Mine Sighted (default ON)
//! 5. Target Defeated / New Target (default OFF)
//! 6. Combat Action / Ability / Weapon Ineffective (default OFF)
//! 7. Party Member Injured <= 25% HP (default OFF)
//!
//! When several triggers fire in the same tick, the game pauses once with the
//! highest-priority reason tag. The host forwards the reason tag to the view
//! module (`MOD_NOTICE_TAG_PAUSE_REASON`) so the HUD shows the matching banner.

use mod_abi::sim_v7::{SimCmdRequestPause, pause_flags, sim_cmd};

use crate::host;

pub const ENEMY_SIGHTED: u16 = 1;
pub const ROUND_END: u16 = 2;
pub const MINE_SIGHTED: u16 = 3;
pub const PARTY_DOWN: u16 = 4;
pub const TARGET_DEFEATED: u16 = 5;
pub const WEAPON_INEFFECTIVE: u16 = 6;
pub const PARTY_INJURED: u16 = 7;
/// The player pressed the pause key.
pub const MANUAL: u16 = 100;

/// Highest-priority trigger wins when multiple fire on the same tick.
pub fn priority(reason: u16) -> u8 {
    match reason {
        PARTY_DOWN => 7,
        PARTY_INJURED => 6,
        ENEMY_SIGHTED => 5,
        MINE_SIGHTED => 4,
        WEAPON_INEFFECTIVE => 3,
        TARGET_DEFEATED => 2,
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

/// The settings that turn each of the 7 autopause triggers on or off.
pub struct Triggers {
    pub enemy_sighted: bool,
    pub party_down: bool,
    pub round_end: bool,
    pub mine_sighted: bool,
    pub target_defeated: bool,
    pub weapon_ineffective: bool,
    pub party_injured: bool,
}

impl Triggers {
    pub fn read() -> Self {
        Triggers {
            enemy_sighted: host::setting_bool("autopause_enemy_sighted", true),
            party_down: host::setting_bool("autopause_party_down", true),
            round_end: host::setting_bool("autopause_round_end", false),
            mine_sighted: host::setting_bool("autopause_mine_sighted", true),
            target_defeated: host::setting_bool("autopause_target_defeated", false),
            weapon_ineffective: host::setting_bool("autopause_weapon_ineffective", false),
            party_injured: host::setting_bool("autopause_party_injured", false),
        }
    }
}
