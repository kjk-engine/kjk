//! Phase A of the Classic combat mode rework. Each test checks one of the
//! eight regressions that the Classic mode's work of 10 December 2026 caused
//! in the real-time mode, by the number the real-time regression review gave
//! it.
//!
//! - Finding 1. A TSL run that starts in the Classic mode keeps TSL's start.
//! - Finding 3. Dueling leaves out a stun baton in K1, in both modes.
//! - Finding 5. The container screen moves the pointer only in the Classic
//!   mode.
//! - Finding 10. A scripted attack on a door ends when the door opens.
//! - Finding 13. A mod's banner hides the solo "Paused" line only in the
//!   Classic mode.
//! - Finding 14. F7 saves no combat mode in a run with `--saber-rules`.
//! - Finding 17. A gait change keeps one fade speed.
//! - Finding 19. The reticle points are measured only while a view mod is
//!   mounted.
//!
//! The tests of findings 1, 5, 14, 17 and 19 need `--features rig`, because
//! their code is in the game's and the launcher's libraries.

use crate::classic_mock;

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

/// Finding 1. Only a K1 run that starts in the Classic mode plays K1's
/// level-1 soldier. A TSL run in the Classic mode keeps TSL's start, and a
/// run whose Combat Mode option chooses the real-time mode keeps the normal
/// start.
#[test]
fn a_tsl_run_in_the_classic_mode_keeps_tsls_start() {
    approved_tests::init_stage_plugins();
    #[cfg(not(feature = "rig"))]
    println!("a_tsl_run_in_the_classic_mode_keeps_tsls_start skipped: run with --features rig");
    #[cfg(feature = "rig")]
    probed("classic start mode", &kjk::probes::classic_start_mode(), 2);
}

/// Finding 3. In K1, Dueling gives no bonus to a character who fights with
/// a stun baton, in the real-time mode and in the Classic mode. It still
/// gives +3 to hit and +3 to defence with Master Dueling and a one-handed
/// blade. TSL still counts the stun baton until its rule is checked.
#[test]
fn dueling_leaves_out_a_stun_baton_in_k1() {
    approved_tests::init_stage_plugins();
    use sim::combat::passive;
    use sim::combat::sheet::{feats, flags};
    use sim::combat::{Sheet, Weapon};
    // Base item rows 1 (a stun baton) and 2 (a short sword).
    let (baton, sword) = (1, 2);
    let sheet = |row: u16, tsl: bool| Sheet {
        feats: feats::DUELING
            .iter()
            .fold(Sheet::dev_jedi().feats, |rows, feat| rows.with(*feat)),
        weapons: [Some(Weapon::plain(row, 1, 6, (1, 2), 0, [0; 3])), None],
        flags: if tsl { flags::TSL } else { 0 },
        ..Sheet::dev_jedi()
    };
    let bare = |row: u16, tsl: bool| Sheet {
        feats: Sheet::dev_jedi().feats,
        ..sheet(row, tsl)
    };
    // The weapon, whether the game is TSL, and Master Dueling's bonus.
    // Phase H (C16): stun baton never counts for Dueling in either K1 or TSL.
    let cases = [(baton, false, 0), (sword, false, 3), (baton, true, 0)];
    for (row, tsl, bonus) in cases {
        let duelist = sheet(row, tsl);
        let plain = bare(row, tsl);
        assert_eq!(
            passive::dueling(&duelist),
            bonus,
            "Dueling with base item {row}, TSL {tsl}"
        );
        assert_eq!(
            passive::hand_attack(&duelist, 0) - passive::hand_attack(&plain, 0),
            bonus,
            "the real-time attack bonus with base item {row}, TSL {tsl}"
        );
        assert_eq!(
            duelist.defence() - plain.defence(),
            bonus,
            "the real-time defence with base item {row}, TSL {tsl}"
        );
    }
    classic_dueling::leaves_out_a_stun_baton();
}

/// The Classic mode's own Dueling rule for finding 3.
mod classic_dueling {
    use super::classic_mock::*;

    /// The attack bonus of a K1 fighter's first blow in one Classic round
    /// with `weapon`, with Master Dueling (`rank` 3) or without it (0).
    fn first_bonus(weapon: WeaponView, rank: u8) -> i32 {
        let mut guest = load_sim_guest();
        let mut host = MockSimHost::new();
        let mut attacker = fighter(1, true, [0.0; 3], weapon);
        attacker.sheet.dueling_rank = rank;
        host.actors.insert(1, attacker);
        host.actors
            .insert(2, fighter(2, false, [1.0, 0.0, 0.0], melee_weapon(false)));
        host.set_rolls(&[9, 0, 0, 0]);
        run_one_round(&mut guest, &mut host, K1, None, 1000);
        let blow = (host.blows().into_iter())
            .find(|blow| blow.attacker == 1)
            .expect("the attacker dealt a blow");
        i32::from(blow.roll_bonus)
    }

    /// In K1, the Classic mode adds Master Dueling's +3 with a one-handed
    /// blade and nothing with a stun baton.
    pub fn leaves_out_a_stun_baton() {
        let baton = WeaponView {
            delivery: 2,
            ..melee_weapon(false)
        };
        for (weapon, what, bonus) in [
            (melee_weapon(false), "a one-handed blade", 3),
            (baton, "a stun baton", 0),
        ] {
            assert_eq!(
                first_bonus(weapon, 3) - first_bonus(weapon, 0),
                bonus,
                "the Classic mod's Master Dueling with {what}"
            );
        }
    }
}

/// Finding 5. In the real-time mode the container screen never moves the
/// pointer. In the Classic mode it moves the pointer to its item list when
/// it opens, and back when it closes.
#[test]
fn the_container_screen_keeps_the_real_time_pointer() {
    approved_tests::init_stage_plugins();
    #[cfg(not(feature = "rig"))]
    println!("the_container_screen_keeps_the_real_time_pointer skipped: run with --features rig");
    #[cfg(feature = "rig")]
    probed("container pointer", &kjk_game::loot_pointer_probes(), 2);
}

/// Finding 10. A script's attack on a locked door can break the door while
/// the door is shut. Once the door stands open, the attack ends, because no
/// one can target an open door. TSL's Telos force fields open to Bao-Dur's
/// blow and stay locked, so his attack ends when a field opens.
#[test]
fn a_scripted_attack_on_a_door_ends_when_the_door_opens() {
    approved_tests::init_stage_plugins();
    use sim::module::ObjectKind;
    let level = approved_tests::proving_ground();
    let gate = (level.placed().iter())
        .find(|object| object.tag == "gate")
        .cloned()
        .expect("the proving ground has a gate");
    let door = |open: u8| sim::script::Thing {
        id: script_ncs::vm::ObjectId(1),
        kind: Some(ObjectKind::Door),
        index: Some(0),
        facts: Some(gate.clone()),
        position: gate.position,
        yaw: gate.yaw,
        hp: Some((10, 10)),
        open: Some(open),
        locked: Some(true),
        sound: None,
        trap: 0,
        character: None,
        persona: None,
        away: false,
    };
    assert!(door(0).breakable(), "a shut locked door can be broken");
    assert!(
        !door(1).breakable(),
        "an open door is attacked no more, locked or not"
    );
}

/// Finding 13. In the real-time mode, the solo "Paused" line shows even
/// while a mod sets a bus key that ends in `:banner`. In the Classic mode,
/// the mod's banner takes the line's place.
#[test]
fn the_solo_paused_line_shows_in_the_real_time_mode() {
    approved_tests::init_stage_plugins();
    use ui::bus::BusValue;
    use ui::screens::hud::calls_shown;
    let paused = |classic: bool| {
        let mut vm = ui::vm::ViewModel::default();
        vm.calls.banner = Some("Paused".to_string());
        vm.calls.only_paused = true;
        assert!(
            vm.bus.set_mod("some.mod", "banner", BusValue::Bool(true)),
            "a mod sets its banner key"
        );
        // In the Classic mode, the mod's mode provides KOTOR's HUD.
        vm.bus
            .populate_mode_parts(classic.then_some("some.mod"), classic);
        vm
    };
    assert!(
        calls_shown(&paused(false)),
        "the real-time mode shows the solo Paused line"
    );
    assert!(
        !calls_shown(&paused(true)),
        "the Classic mode shows the mod's banner in the line's place"
    );
}

/// Finding 14. In a run started with `--saber-rules`, the screens' copy of
/// the settings says that the run holds its saber rules. The Switch Combat
/// Mode key then saves no combat mode. In a normal run it saves the mode it
/// switched to.
#[test]
fn f7_saves_no_combat_mode_in_a_run_with_saber_rules() {
    approved_tests::init_stage_plugins();
    #[cfg(not(feature = "rig"))]
    println!("f7_saves_no_combat_mode_in_a_run_with_saber_rules skipped: run with --features rig");
    #[cfg(feature = "rig")]
    {
        use kjk_game::settings::{SABER_RULES_HELD, Settings, hold_saber_rules};
        let rules = sim::combat::saber::SaberRules::named("advanced").expect("the Advanced rules");
        hold_saber_rules(rules);
        let shown = Settings::defaults().values_shown();
        assert_eq!(
            shown.get(SABER_RULES_HELD).map(String::as_str),
            Some("true"),
            "the screens know that the run holds its saber rules"
        );
        probed(
            "switch writes",
            &kjk_game::combat_modes::switch_writes_probes(),
            2,
        );
    }
}

/// Finding 17. A gait change keeps one fade speed from its start to its
/// end, also when the old clip is dropped before the new clip shows in full.
#[test]
fn a_gait_change_keeps_one_fade_speed() {
    approved_tests::init_stage_plugins();
    #[cfg(not(feature = "rig"))]
    println!("a_gait_change_keeps_one_fade_speed skipped: run with --features rig");
    #[cfg(feature = "rig")]
    probed("gait fade", &kjk_game::gait_probes::fade_speed_probes(), 1);
}

/// A lightsaber hilt held unlit walks on KOTOR's own clips, as one put away
/// does. A lit blade, a sword, a hilt held with a blaster and a blaster alone
/// keep JA's pose.
#[test]
fn an_unlit_hilt_walks_on_kotors_clips() {
    approved_tests::init_stage_plugins();
    #[cfg(not(feature = "rig"))]
    println!("an_unlit_hilt_walks_on_kotors_clips skipped: run with --features rig");
    #[cfg(feature = "rig")]
    probed("unlit hilt", &kjk_game::gait_probes::unlit_hilt_probes(), 1);
}

/// Finding 19. With no view mod mounted, the game does not measure the drawn
/// models' reticle points.
#[test]
fn the_reticle_points_wait_for_a_view_mod() {
    approved_tests::init_stage_plugins();
    #[cfg(not(feature = "rig"))]
    println!("the_reticle_points_wait_for_a_view_mod skipped: run with --features rig");
    #[cfg(feature = "rig")]
    probed(
        "drawn targets",
        &kjk_game::target_view::drawn_targets_probes(),
        1,
    );
}
