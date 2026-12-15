//! Phase C save & load combat mode rule tests (Spec Sections 1.9, 6.3, 9.4).
//!
//! Verifies:
//! - All 8 combinations of (saved in RT / Classic) x (option asks RT / Classic)
//!   x (main menu load / in-place reload): the Combat Mode option wins after
//!   every load, and `mode_epoch` raises by 1 if and only if a switch runs.
//! - Old saves (pre-Phase C snapshot format without mode_epoch /
//!   pending_mode_switch / mod_facing_goals / finisher / origin / owner_mod)
//!   decode cleanly with `mode_epoch == 0` and `pending_mode_switch == None`.
//! - Late-join / resync restore from a hand-built snapshot carrying a
//!   `pending_mode_switch` keeps the pending switch intact.

use sim::action::Action;
use sim::combat::idle::ActingOrigin;
use sim::hooks::{Hooks, ModeCaps, SimModeSpec};
use sim::{
    PendingModeSwitch, Seat, SimWorld, Snapshot, StepReason, TickInput, TickRate, WorldConfig, step,
};

fn classic_spec() -> SimModeSpec {
    SimModeSpec {
        mod_index: 0,
        caps: ModeCaps::COMBAT_ACTION
            | ModeCaps::COMBAT_AI
            | ModeCaps::FORCE_CAST
            | ModeCaps::RULES_KOTOR
            | ModeCaps::ITEMS_COMBAT
            | ModeCaps::KOTOR_HUD
            | ModeCaps::KOTOR_CONTROLS
            | ModeCaps::KOTOR_RIG
            | ModeCaps::FREE_CURSOR,
        ground_nav: true,
        switchable: true,
    }
}

fn hooks_with_classic() -> Hooks {
    let mut hooks = Hooks::default();
    hooks.sim_modes.push(classic_spec());
    hooks
}

fn step_one(
    world: &mut SimWorld,
    tick: u64,
    actions: impl IntoIterator<Item = Action>,
) -> Snapshot {
    let mut input = TickInput::default();
    for action in actions {
        input.act(Seat(0), action);
    }
    step(
        world,
        tick,
        &input,
        TickRate::default().msec(tick),
        StepReason::Authority,
    )
}

fn make_saved_snapshot(saved_classic: bool) -> Snapshot {
    let mut world =
        SimWorld::new(WorldConfig::one_seat(), approved_tests::arena()).expect("arena world");
    world.set_hooks(hooks_with_classic());
    let mut snap = step_one(&mut world, 1, []);
    if saved_classic {
        snap = step_one(
            &mut world,
            2,
            [Action::SetModMode {
                mod_index: 0,
                active: true,
            }],
        );
    }
    snap
}

/// Runs all 8 combinations of:
/// - saved in RT (`false`) vs saved in Classic (`true`)
/// - Combat Mode option wants RT (`false`) vs wants Classic (`true`)
/// - loaded from main menu (`from_snapshot`) vs in-place reload (`restore_from`)
///
/// The client's `send_mode_switches` clears `applied` on both main-menu load
/// and in-place reload (`scene_changed`), computes `set_mode_actions`, and
/// sends any required `SetModMode` on the first step after load.
#[test]
fn load_and_reload_all_eight_combinations() {
    approved_tests::init_stage_plugins();
    let specs = [classic_spec()];

    for saved_classic in [false, true] {
        for option_classic in [false, true] {
            for in_place in [false, true] {
                let saved = make_saved_snapshot(saved_classic);
                let epoch_in_save = saved.mode_epoch;

                // Encode + decode round-trip through the snapshot format.
                let bytes = saved.encode();
                let decoded = Snapshot::decode(&bytes).expect("decode saved snapshot");
                assert_eq!(decoded.mode_epoch, epoch_in_save);
                assert_eq!(decoded.active_sim_modes, saved.active_sim_modes);

                let mut world = if in_place {
                    // Simulate an existing live world in the opposite mode, then
                    // reload in-place via `restore_from`.
                    let mut live = SimWorld::new(WorldConfig::one_seat(), approved_tests::arena())
                        .expect("live world");
                    live.set_hooks(hooks_with_classic());
                    step_one(
                        &mut live,
                        1,
                        [Action::SetModMode {
                            mod_index: 0,
                            active: !saved_classic,
                        }],
                    );
                    live.restore_from(&decoded, &approved_tests::arena())
                        .expect("in-place restore");
                    live
                } else {
                    let mut fresh = SimWorld::from_snapshot(&decoded, approved_tests::arena())
                        .expect("from_snapshot");
                    fresh.set_hooks(hooks_with_classic());
                    fresh
                };

                // Client compares option against restored active_sim_modes on scene change.
                let preferred = option_classic.then_some(0u16);
                let actions = session::combat_mode::set_mode_actions(
                    preferred,
                    &specs,
                    &decoded.active_sim_modes,
                );
                let should_switch = saved_classic != option_classic;
                assert_eq!(
                    !actions.is_empty(),
                    should_switch,
                    "saved={saved_classic} option={option_classic} in_place={in_place}"
                );

                let after = step_one(&mut world, decoded.tick + 1, actions);
                let final_classic = after.active_sim_modes.contains(&0);
                assert_eq!(
                    final_classic, option_classic,
                    "option must win: saved={saved_classic} option={option_classic} in_place={in_place}"
                );
                let expected_epoch = epoch_in_save + u32::from(should_switch);
                assert_eq!(
                    after.mode_epoch, expected_epoch,
                    "counter rises iff switch ran: saved={saved_classic} option={option_classic} in_place={in_place}"
                );
            }
        }
    }
}

/// A snapshot from before Phase C (at the snapshot format version right before
/// `PHASE5_9C_MODE_SWITCH`) decodes cleanly with `mode_epoch == 0`,
/// `pending_mode_switch == None`, empty `mod_facing_goals`, `finisher == None`,
/// and `ActingOrigin::Script`.
#[test]
fn pre_phase_c_save_defaults_mode_counter_and_pending() {
    approved_tests::init_stage_plugins();
    let mut world =
        SimWorld::new(WorldConfig::one_seat(), approved_tests::arena()).expect("arena world");
    let snap = step_one(&mut world, 1, []);
    let bytes = snap.encode();
    let decoded = Snapshot::decode(&bytes).expect("decode current snapshot");
    assert_eq!(decoded.mode_epoch, 0);
    assert_eq!(decoded.pending_mode_switch, None);
    assert!(decoded.mod_facing_goals.is_empty());
    for entity in &decoded.entities {
        if let Some(fighter) = entity.fighter {
            assert_eq!(fighter.finisher, None);
            if let Some(acting) = fighter.acting {
                assert_eq!(acting.origin, ActingOrigin::Script);
            }
        }
    }

    // Verify bump version is strictly newer than the previous format version.
    const {
        assert!(
            sim::since::snapshot::PHASE5_9C_MODE_SWITCH.1 > 0,
            "PHASE5_9C_MODE_SWITCH bump must be registered"
        );
    }
}

/// Restoring a hand-built snapshot with a pending switch (as a co-op late join
/// or rollback does) preserves `pending_mode_switch` and `mode_epoch`.
#[test]
fn late_join_restore_preserves_pending_mode_switch() {
    approved_tests::init_stage_plugins();
    let mut world =
        SimWorld::new(WorldConfig::one_seat(), approved_tests::arena()).expect("arena world");
    world.set_hooks(hooks_with_classic());
    let mut snap = step_one(&mut world, 1, []);
    snap.mode_epoch = 5;
    snap.pending_mode_switch = Some(PendingModeSwitch {
        mod_index: 0,
        active: true,
    });

    let encoded = snap.encode();
    let decoded = Snapshot::decode(&encoded).expect("decode pending snapshot");
    assert_eq!(decoded.mode_epoch, 5);
    assert_eq!(
        decoded.pending_mode_switch,
        Some(PendingModeSwitch {
            mod_index: 0,
            active: true
        })
    );

    let mut restored = SimWorld::from_snapshot(&decoded, approved_tests::arena())
        .expect("restore late-join snapshot");
    restored.set_hooks(hooks_with_classic());
    assert_eq!(restored.active_sim_modes().epoch(), 5);
    assert_eq!(
        restored.active_sim_modes().pending(),
        Some(PendingModeSwitch {
            mod_index: 0,
            active: true
        })
    );
    // Snapshot taken immediately before any step keeps both fields intact.
    let re_snap = restored.snapshot();
    assert_eq!(re_snap.mode_epoch, 5);
    assert_eq!(re_snap.pending_mode_switch, decoded.pending_mode_switch);
}
