//! Phase C client mode reset tests (Spec Sections 1.7, 2.3, 6.3, 9.4).
//!
//! Verifies:
//! - `ModeGeneration` tracking and one-frame `mode_changed` / `scene_changed` flags.
//! - `reset_mode_client_state` resetting every resource listed in Section 1.7.
//! - `loot::park_pointer` restoring the pointer and clearing `Parked` on switch.
//! - `send_mode_switches` clearing `applied` only on scene change (case 16),
//!   guest F7 refusal feedback, dead-party F7 refusal feedback, and pending-switch
//!   feedback lines.
//! - `StealthToggleLatch` holding a click across paused steps until the first
//!   running step (case 14c).
//! - `view_mods` clearing `prev_held` / `drag_from` and exporting `MODE_CHANGED`.
//! - `bar_view::use_bar` and `wheel_view::steer` capability gates (`force.cast`,
//!   `items.combat`).
//! - `pad::classic_mode_suppressed` keyboard & gamepad suppression (`input.kotor_controls`).

use mod_abi::view::frame_flags;
use session::combat_mode::StealthToggleLatch;

/// Prints each probe's finding and fails when any probe failed or fewer
/// than `at_least` ran.
#[cfg(feature = "rig")]
fn probed<N: AsRef<str>>(what: &str, checks: &[(N, Result<String, String>)], at_least: usize) {
    for (name, result) in checks {
        let name = name.as_ref();
        match result {
            Ok(detail) => println!("ok   {name}: {detail}"),
            Err(detail) => println!("FAIL {name}: {detail}"),
        }
    }
    let failed: Vec<&str> = checks
        .iter()
        .filter(|(_, result)| result.is_err())
        .map(|(name, _)| name.as_ref())
        .collect();
    assert!(checks.len() >= at_least, "{what} probes went missing");
    assert!(failed.is_empty(), "{what} probes failed: {failed:?}");
}

/// View ABI `frame_flags::MODE_CHANGED` is bit 10 and distinct from all
/// existing flags.
#[test]
fn view_abi_mode_changed_flag_is_distinct() {
    approved_tests::init_stage_plugins();
    let existing = frame_flags::PAUSED
        | frame_flags::TALKING
        | frame_flags::CAMERA_TAKEN
        | frame_flags::UI_OPEN
        | frame_flags::LOOK_STEER_ALLOWED
        | frame_flags::MODE_ACTIVE
        | frame_flags::MINIGAME
        | frame_flags::CLICK_TO_MOVE
        | frame_flags::DEBUG_OVERLAY
        | frame_flags::IN_COMBAT;
    assert_eq!(frame_flags::MODE_CHANGED, 1 << 10);
    assert_eq!(frame_flags::MODE_CHANGED & existing, 0);
}

/// Session-level StealthToggleLatch edge pulse semantics (case 14c): when a
/// host skips `next_bit` while paused, the click survives any number of paused
/// ticks and fires on the first running step, then clears.
#[test]
fn stealth_latch_survives_pause_until_running_step() {
    approved_tests::init_stage_plugins();
    let mut latch = StealthToggleLatch::default();
    latch.request_toggle();
    // Paused ticks do not call `next_bit`; on the first running tick it fires once.
    assert!(latch.next_bit(false));
    assert!(!latch.next_bit(false));
    // Reset clears an armed toggle.
    latch.request_toggle();
    latch.reset();
    assert!(!latch.next_bit(false));
}

/// Full headless Bevy `App` client reset suite (needs `--features rig`).
#[cfg(feature = "rig")]
#[test]
fn client_mode_reset_and_gates_headless_bevy() {
    approved_tests::init_stage_plugins();
    let mut checks = kjk_game::combat_modes::client_mode_reset_probes();
    checks.extend(game_action_hud::mode_gate_probes());
    checks.extend(game_rtwp_hud::mode_reset_probes());
    probed("client mode reset", &checks, 9);
}
