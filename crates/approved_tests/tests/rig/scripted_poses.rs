//! When a script's animation goes on being drawn on a body
//! (`kjk_game::acting`). A duelist who gives up falls to the ground with the
//! sword still in the hand, and Darth Malak kneels with his lightsaber out.
//! These tests read the game's library, so they run by hand with
//! `--features rig`.

use kjk_game::acting::{kept_on, undisturbed};
use sim::combat::Fighter;
use sim::combat::fighter::Sheath;
use sim::combat::idle::Acting;

/// `ANIMATION_LOOPING_DEAD`, which a beaten duelist plays.
const LOOPING_DEAD: u16 = 26;
/// When the script plays it (sim ms).
const SINCE: u64 = 10_000;
/// When the conversation about it begins (sim ms).
const TALK: u64 = SINCE + 3000;

/// Whether the pose of a fighter that `set` changed is drawn as the
/// conversation begins, no conversation having stopped the world before.
fn pose_lasts(moving: bool, set: impl FnOnce(&mut Fighter)) -> bool {
    let acting = Acting {
        animation: LOOPING_DEAD,
        since: SINCE,
        ms: 360_000,
        origin: Default::default(),
    };
    let mut fighter = Fighter::fresh(100, 0);
    fighter.acting = Some(acting);
    set(&mut fighter);
    let ms = TALK as f64;
    let still = undisturbed(&fighter, Some(&acting), moving, ms);
    kept_on(&acting, (still, moving, fighter.alive(), false), ms)
}

#[test]
fn weapon_in_hand_keeps_scripted_pose() {
    for sheath in [
        Sheath::Fight,
        Sheath::Lit,
        Sheath::Drawn,
        Sheath::Holstering,
        Sheath::Holstered,
    ] {
        for lit in [false, true] {
            let lasts = pose_lasts(false, |fighter| {
                fighter.sheath = sheath;
                fighter.saber.on = lit;
            });
            assert!(lasts, "{sheath:?}, saber lit {lit}: the body stood up");
        }
    }
}

#[test]
fn fight_or_walk_breaks_scripted_pose() {
    type Set = fn(&mut Fighter);
    let cases: [(&str, bool, Set); 4] = [
        ("walking", true, |_| {}),
        ("in combat", false, |f| f.combat_until = TALK + 1000),
        ("attacking", false, |f| f.saber.out_until = TALK + 1000),
        ("dead", false, |f| f.life = sim::combat::fighter::Life::Dead),
    ];
    for (name, moving, set) in cases {
        assert!(!pose_lasts(moving, set), "{name}: the pose went on");
    }
}
