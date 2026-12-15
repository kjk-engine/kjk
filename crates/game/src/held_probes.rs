//! What a held body plays, as the games' executables have it
//! (`acting::of_state`), how a scripted clip takes over
//! (`acting::blended_in`), and that clips handed one to the next, as
//! conversation lines hand them (TSL's `101awake`: the Exile afloat line
//! after line, then sinking), never leave the body under them showing.

use std::collections::BTreeMap;

use bevy::prelude::*;
use sim::combat::effects::state;
use sim::combat::idle::Acting;

use crate::probe_kit::{Checks, check, not_installed};
use crate::{acting, viewer};

pub fn probes() -> Checks {
    vec![
        ("each state's clip", states_play_their_clips()),
        (
            "a long hold's clip from its start",
            long_hold_plays_from_start(),
        ),
        ("a clip's blend", clips_blend_as_the_engine_does()),
        ("clips handed on cover the body", clips_handed_on_cover()),
        (
            "a moving droid shoots with its upper body",
            moving_shot_keeps_legs(),
        ),
    ]
}

/// HK-47 (`p_hk47`, a body on its own clips) firing his rifle (`b7a1`):
/// standing, the shot poses his whole body; walking or running, only his
/// upper body, so his legs keep walking. His walk and run with the rifle
/// held up (`walkrf`, `runrf`) are bound for a fight. The Discord report
/// "hk47": HK-47 looked wrong shooting while he moved, his legs frozen in
/// the standing shot and his rifle hanging as he ran.
fn moving_shot_keeps_legs() -> Result<String, String> {
    const HK: &str = "p_hk47";
    let Some(index) = crate::k1_index() else {
        return Ok(not_installed(vfs::Game::Kotor1));
    };
    let resolver = crate::k1_open(&index, None)?;
    let ir = viewer::model(&resolver, HK)?.ok_or(format!("{HK}: no model"))?;
    let clips = viewer::scripted_clips(
        &mut BTreeMap::new(),
        &resolver,
        (vfs::Game::Kotor1, false),
        &ir,
    )?;
    let node = |name: &str| {
        ir.nodes
            .iter()
            .position(|n| n.name.eq_ignore_ascii_case(name))
    };
    let (thigh, arm) = node("r_thigh")
        .zip(node("r_upper_arm"))
        .ok_or(format!("{HK}: no r_thigh or r_upper_arm"))?;
    let rest = crate::cast::rest_of(&ir);
    let mut world = World::new();
    let nodes: Vec<Entity> = rest
        .iter()
        .map(|_| world.spawn(Transform::IDENTITY).id())
        .collect();
    let bound = acting::bind(&viewer::Placed::at(ir, [0.0; 3]), &clips, &nodes);
    // A shot begun (the weapon timer rising), shown 300 ms in.
    let shot = |moving: bool| {
        let mut attack = acting::Attack::default();
        let mut fighter = sim::combat::Fighter::fresh(10, 0);
        for wait in [500, 1500] {
            fighter.weapon_wait_ms = wait;
            attack.follow(Some(&fighter));
        }
        attack.shown(&bound, 0.0, (acting::RIFLE_WIELD, moving));
        (attack.shown(&bound, 300.0, (acting::RIFLE_WIELD, moving))).map(|(clip, ..)| {
            (
                clip.name().to_string(),
                clip.poses(nodes[thigh]),
                clip.poses(nodes[arm]),
            )
        })
    };
    let (standing, moving) = (shot(false), shot(true));
    let gait: Vec<&str> = (bound.iter())
        .filter(|(animation, _)| (acting::RIFLE_GAIT..acting::RIFLE_GAIT + 2).contains(animation))
        .map(|(_, clip)| clip.name())
        .collect();
    let want = |name: &str, legs: bool| Some((name.to_string(), legs, true));
    check(
        standing == want("b7a1", true)
            && moving == want("b7a1", false)
            && gait == ["walkrf", "runrf"],
        format!(
            "standing shot (clip, poses a thigh, poses an arm) {standing:?}; moving {moving:?}; rifle walk and run {gait:?}"
        ),
    )
}

/// K1's body (Deadeye Duncan's) and two of its loops: `ANIMATION_LOOPING_DEAD`
/// and `ANIMATION_LOOPING_PAUSE`.
const BODY: &str = "pmbcm";
const DEAD: u16 = 26;
const PAUSE: u16 = 0;
const FRAME_MS: u64 = 16;
/// How much of the body under the clips may show once the first has
/// blended in.
const UNDER_MOST: f32 = 0.01;

/// Line by line as a conversation plays them: a loop for 2 s, the same loop
/// again for 2 s (carried on), another loop for 2 s (blended over the
/// first), then a clip played once for longer than it lasts (held on its
/// end). From the first clip's blend on, the share of the body left under
/// the clips (the product of `1 − weight`) stays at most `UNDER_MOST`.
fn clips_handed_on_cover() -> Result<String, String> {
    let Some(index) = crate::k1_index() else {
        return Ok(not_installed(vfs::Game::Kotor1));
    };
    let resolver = crate::k1_open(&index, None)?;
    let ir = viewer::model(&resolver, BODY)?.ok_or(format!("{BODY}: no model"))?;
    let clips = viewer::scripted_clips(
        &mut BTreeMap::new(),
        &resolver,
        (vfs::Game::Kotor1, false),
        &ir,
    )?;
    let once = (clips.iter())
        .map(|&(animation, _)| animation)
        .find(|&animation| {
            (sim::combat::idle::FIRE_AND_FORGET..asset_odyssey::creature::LOOPED)
                .contains(&animation)
        })
        .ok_or(format!("{BODY}: no clip played once"))?;
    let rest = crate::cast::rest_of(&ir);
    let mut world = World::new();
    let nodes: Vec<Entity> = rest
        .iter()
        .map(|_| world.spawn(Transform::IDENTITY).id())
        .collect();
    let bound = acting::bind(&viewer::Placed::at(ir, [0.0; 3]), &clips, &nodes);
    let lines = [
        (DEAD, 0, 2000),
        (DEAD, 2000, 2000),
        (PAUSE, 4000, 2000),
        (once, 6000, 8000),
    ];
    let mut shows = acting::Shows::default();
    let mut worst = (0.0_f32, 0);
    for now in (0..14_000).step_by(FRAME_MS as usize) {
        let acting = lines.iter().rev().find(|&&(_, since, _)| now >= since).map(
            |&(animation, since, ms)| Acting {
                animation,
                since,
                ms,
                origin: Default::default(),
            },
        );
        shows.follow(acting, (true, false, true, true), now as f64);
        let under: f32 = (shows.shown(&bound, now as f64, (0, None)))
            .map(|(_, _, weight)| 1.0 - weight)
            .product();
        if now >= 500 && under > worst.0 {
            worst = (under, now);
        }
    }
    let (under, at) = worst;
    check(
        under <= UNDER_MOST,
        format!(
            "at most {under:.3} of the body under the clips (at {at} ms), clip {once} played once"
        ),
    )
}

fn states_play_their_clips() -> Result<String, String> {
    let held = [
        (state::CONFUSED, None),
        (state::FRIGHTENED, None),
        (state::DROID_STUN, Some(acting::DISABLED)),
        (state::STUNNED, Some(acting::DAZED)),
        (state::PARALYZED, Some(acting::PARALYZED)),
        (state::SLEEP, Some(acting::ASLEEP)),
        (state::CHOKE, Some(acting::CHOKED)),
        (state::WHIRLWIND, Some(acting::WHIRLWIND)),
        (state::CRUSH, Some(acting::CRUSHED)),
        (state::MIND_TRICK, Some(acting::DAZED)),
        (state::DROID_SCRAMBLE, Some(acting::DAZED)),
        (state::DROID_CONFUSED, None),
    ];
    for (state, clip) in held {
        if acting::of_state(state) != clip {
            return Err(format!("state {state} plays {:?}", acting::of_state(state)));
        }
    }
    Ok(format!("{} states", held.len()))
}

/// A combat hold that lasts longer than a stun without a duration (a Force
/// Whirlwind held for its whole length, which the bug report "not spinning
/// in the whirlwind" showed standing idle) plays its clip from the moment
/// it takes hold, and again from where it went on after a failed saving
/// throw. Before, the clip was reckoned from a stun's length before the
/// hold's end, so it began only near the end. Covering the ears is reckoned
/// from its own start.
fn long_hold_plays_from_start() -> Result<String, String> {
    use sim::combat::force::{HoldKind, ja};
    use sim::script::effects::Hold;
    let start = 10_000;
    let mut fighter = sim::combat::Fighter::fresh(10, 0);
    let force = &mut fighter.force;
    if !force.hold(start, ja::LONGEST_MS, HoldKind::Combat(None)) {
        return Err("the hold did not take".to_string());
    }
    force.hold = Hold::Whirlwind;
    let shown = |fighter: &sim::combat::Fighter, at: u64| {
        crate::cast::drawn_acting(fighter, false, at as f64, false)
            .map(|acting| (acting.animation, acting.since))
    };
    let first = shown(&fighter, start + 100);
    fighter.force.struggle(fighter.force.save_due, false);
    let later = shown(&fighter, fighter.force.save_due - 100);
    let mut ears = sim::combat::Fighter::fresh(10, 0);
    ears.force.cover_ears(start);
    let covered = ears.force.held_since();
    let want = Some((acting::WHIRLWIND, start));
    check(
        first == want && later == want && covered == start,
        format!(
            "first {first:?}, after a failed save {later:?}, ears from {covered} (want {want:?})"
        ),
    )
}

fn clips_blend_as_the_engine_does() -> Result<String, String> {
    let at = acting::blended_in;
    if at(0.0, 1.0) != 0.0 {
        return Err("shows before it begins".to_string());
    }
    if at(1.0, 1.0) != 1.0 || at(0.3, 0.2) != 1.0 {
        return Err("not whole by its transition time".to_string());
    }
    if at(0.0, 0.0) != 1.0 {
        return Err("a clip of no transition does not cut straight in".to_string());
    }
    let quarter = at(0.25, 1.0);
    if !(0.8..1.0).contains(&quarter) {
        return Err(format!("{quarter} shown a quarter second in"));
    }
    Ok(format!("{quarter:.2} shown a quarter second into 1 s"))
}
