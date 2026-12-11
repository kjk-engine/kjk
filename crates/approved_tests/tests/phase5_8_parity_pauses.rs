//! K1's Target Changed and Menu Used pauses (R15 of `PARITY-FIXES.md`), run
//! in the built Classic mod against the mock host.
//!
//! In K1 the game pauses for Target Changed when the player presses the next
//! target or the previous target key while the character that the player
//! controls is in combat. This pause is on by default. The game pauses for
//! Menu Used when the player scrolls a column of the target menu or a slot
//! of the action bar. This pause is off by default. Both pauses wait for the
//! delay that a door action starts, like every other automatic pause in K1.

#![cfg(all(feature = "wasm", feature = "script-mods"))]

mod classic_mock;

use classic_mock::*;

const PLAYER: u32 = 1;
const ENEMY: u32 = 2;

/// The inputs that the engine and the view module send to the sim module.
const TAG_TARGET_CHANGED: u16 = 12;
const TAG_MENU_USED: u16 = 13;

/// The pause reasons that the sim module asks for.
const TARGET_CHANGED: u16 = 8;
const MENU_USED: u16 = 9;

/// One case of the table.
struct Case {
    what: &'static str,
    /// The input that the player's key press sends.
    tag: u16,
    /// The settings that the case sets. Every other setting keeps the
    /// default that the sim module uses when the host has no value.
    settings: &'static [(&'static str, bool)],
    /// Whether the character that the player controls is in combat.
    fighting: bool,
    /// Whether the player opened a door on the step before the key press.
    door: bool,
    /// The pauses that the mod asks for at the key press.
    at_once: &'static [u16],
    /// The pauses that the mod asks for in the 2 seconds after it.
    later: &'static [u16],
}

const CASES: &[Case] = &[
    Case {
        what: "the target key in combat pauses the game, which is on by default",
        tag: TAG_TARGET_CHANGED,
        settings: &[],
        fighting: true,
        door: false,
        at_once: &[TARGET_CHANGED],
        later: &[],
    },
    Case {
        what: "the target key out of combat does not pause the game",
        tag: TAG_TARGET_CHANGED,
        settings: &[],
        fighting: false,
        door: false,
        at_once: &[],
        later: &[],
    },
    Case {
        what: "the target key in combat does not pause the game with the setting off",
        tag: TAG_TARGET_CHANGED,
        settings: &[("autopause_target_changed", false)],
        fighting: true,
        door: false,
        at_once: &[],
        later: &[],
    },
    Case {
        what: "a scrolled menu does not pause the game, which is off by default",
        tag: TAG_MENU_USED,
        settings: &[],
        fighting: true,
        door: false,
        at_once: &[],
        later: &[],
    },
    Case {
        what: "a scrolled menu pauses the game in combat with the setting on",
        tag: TAG_MENU_USED,
        settings: &[("autopause_menu_used", true)],
        fighting: true,
        door: false,
        at_once: &[MENU_USED],
        later: &[],
    },
    Case {
        what: "a scrolled menu pauses the game out of combat with the setting on",
        tag: TAG_MENU_USED,
        settings: &[("autopause_menu_used", true)],
        fighting: false,
        door: false,
        at_once: &[MENU_USED],
        later: &[],
    },
    Case {
        what: "a scrolled menu just after a door action pauses the game 1 second later",
        tag: TAG_MENU_USED,
        settings: &[("autopause_menu_used", true)],
        fighting: false,
        door: true,
        at_once: &[],
        later: &[MENU_USED],
    },
    Case {
        what: "the target key just after a door action is dropped, because the \
               player is still in combat a second later",
        tag: TAG_TARGET_CHANGED,
        settings: &[],
        fighting: true,
        door: true,
        at_once: &[],
        later: &[],
    },
];

/// The reasons of the pauses that the mod asked for since the last call.
/// A command that ends a pause is left out.
fn asked(host: &mut MockSimHost) -> Vec<u16> {
    let reasons = (host.pauses().into_iter())
        .filter(|p| p.flags & mod_abi::sim_v7::pause_flags::RESUME == 0)
        .map(|p| p.reason_tag)
        .collect();
    host.cmds.clear();
    reasons
}

fn run(guest: &mut SimGuest, case: &Case) -> (Vec<u16>, Vec<u16>) {
    let mut host = MockSimHost::new();
    for &(key, on) in case.settings {
        host.settings.insert(key.into(), SimSettingValue::Bool(on));
    }
    let mut player = fighter(PLAYER, true, [0.0; 3], melee_weapon(false));
    if case.fighting {
        player.side |= combatant_flags::IN_COMBAT;
    }
    host.actors.insert(PLAYER, player);
    // The enemy stands out of sight, so that no Enemy Sighted pause comes.
    host.actors.insert(
        ENEMY,
        fighter(ENEMY, false, [200.0, 0.0, 0.0], melee_weapon(false)),
    );
    let mut now = 1000;
    host.activate_mode(guest, K1, now);
    let flags = if case.door {
        combat_ctx_flags::DOOR_USED
    } else {
        0
    };
    now += 8;
    host.tick_with(guest, K1, now, flags, 8);
    asked(&mut host);
    host.action_at(guest, now, PLAYER, ENEMY, case.tag, &[]);
    let at_once = asked(&mut host);
    let mut later = Vec::new();
    for _ in 0..250 {
        now += 8;
        host.tick_with(guest, K1, now, 0, 8);
        later.extend(asked(&mut host));
    }
    (at_once, later)
}

#[test]
fn target_changed_and_menu_used_pauses() {
    let Some(art) = built() else { return };
    let mut failed = Vec::new();
    for case in CASES {
        let mut guest = load_sim_guest(art);
        let (at_once, later) = run(&mut guest, case);
        let ok = at_once == case.at_once && later == case.later;
        let mark = if ok { "ok  " } else { "FAIL" };
        println!("{mark} {}: at once {at_once:?}, later {later:?}", case.what);
        if !ok {
            failed.push(case.what);
        }
    }
    assert!(failed.is_empty(), "failed cases: {failed:?}");
}

/// Both Classic packages declare the two inputs and the two settings, with
/// K1's defaults. The sim module's own defaults match them.
#[test]
fn both_packages_declare_the_pauses() {
    let Some(art) = built() else { return };
    for root in [&art.tsl_root, &art.k1_root] {
        let manifest = ModManifest::from_file(&root.join("mod.toml")).expect("manifest");
        for (id, tag) in [
            ("target_changed", TAG_TARGET_CHANGED),
            ("menu_used", TAG_MENU_USED),
        ] {
            let input = (manifest.inputs.iter())
                .find(|i| i.id == id)
                .unwrap_or_else(|| panic!("{} has no input {id}", root.display()));
            assert!(
                matches!(input.kind, record::ModInputKind::Action { tag: t, .. } if t == tag),
                "{id}: {:?}",
                input.kind
            );
        }
        for (key, on) in [
            ("autopause_target_changed", true),
            ("autopause_menu_used", false),
        ] {
            let setting = (manifest.settings.iter())
                .find(|s| s.key == key)
                .unwrap_or_else(|| panic!("{} has no setting {key}", root.display()));
            assert_eq!(setting.default, record::ModSettingValue::Bool(on), "{key}");
        }
    }
}

/// The Classic view module shows K1's words for the two pauses.
#[test]
fn view_banners_for_the_pauses() {
    let Some(art) = built() else { return };
    let mut view = load_view_guest(art);
    let banners = [
        (TARGET_CHANGED, "PAUSED: Target Changed"),
        (MENU_USED, "PAUSED: Menu Used"),
    ];
    for (idx, (reason, banner)) in banners.into_iter().enumerate() {
        let mut input = ViewFrameInput {
            sim_tick: 10 + idx as u64,
            info: ViewFrameInfo {
                view_ms: 1000,
                own_entity: PLAYER,
                flags: frame_flags::PAUSED,
                ..Default::default()
            },
            notices: vec![(
                MOD_ID.to_string(),
                0xFF03,
                vec![reason as u8, (reason >> 8) as u8, 0xFF, 0],
            )],
            mode_active_mods: BTreeSet::from([MOD_ID.to_string()]),
            ..Default::default()
        };
        input.pointer.flags = pointer_flags::IN_WINDOW;
        let ViewStepResult::Ok(out) = view.step(Arc::new(input)) else {
            panic!("view step failed");
        };
        assert_eq!(
            out.bus_writes.get("banner"),
            Some(&ViewBusValue::Text(banner.to_string())),
            "reason {reason}"
        );
    }
}
