//! The named stages of the sim's tick (`docs/SIM.md`, section "Stages").

use sim::{Stage, scheduled_systems, stage_order};

/// The stages of the built tick schedule run in the order of `Stage::ALL`.
#[test]
fn stage_order_matches_table() {
    assert_eq!(stage_order(), Stage::ALL.to_vec());
}

/// The stage IDs, in tick order. A pull request that adds, removes or moves a
/// system in the tick edits this list, so the change shows in review.
#[test]
fn stage_ids_are_pinned() {
    const PINNED: [&str; 42] = [
        "session.breaks",
        "input.drivers",
        "input.minigame",
        "input.scene_hold",
        "input.remote_launch",
        "input.hold_talkers",
        "input.restrict_seats",
        "input.ready_grenades",
        "decide.faces",
        "decide.minds",
        "pre.force",
        "pre.stances",
        "pre.feat_styles",
        "move.actors",
        "move.remote_flight",
        "move.remote_kit",
        "combat.fire",
        "combat.sabers",
        "combat.strikes",
        "combat.grapples",
        "combat.bolts",
        "hit.hurt",
        "hit.objects",
        "hit.party_combat",
        "hit.falls",
        "world.interact",
        "world.party_ready",
        "world.containers",
        "world.locks",
        "world.covert",
        "world.wander",
        "world.spawn_wanderers",
        "post.integrate",
        "post.explore",
        "post.expire",
        "post.history",
        "story.scripts",
        "story.scene_hold",
        "story.apply",
        "story.locks_refused",
        "story.free_shut_in",
        "story.bars",
    ];
    let ids: Vec<&str> = Stage::ALL.iter().map(|stage| stage.id()).collect();
    assert_eq!(ids, PINNED);
}

/// The built schedule has 42 systems, and each belongs to exactly one set of
/// type `Stage`. The points where `bevy_ecs` applies queued commands are not
/// counted.
#[test]
fn every_system_has_one_stage() {
    let systems = scheduled_systems();
    let wrong: Vec<String> = systems
        .iter()
        .enumerate()
        .filter(|(_, system)| system.stages.len() != 1)
        .map(|(at, system)| format!("system {at} ({}) is in {:?}", system.name, system.stages))
        .collect();
    assert!(
        wrong.is_empty(),
        "systems without exactly one stage: {wrong:#?}"
    );
    assert_eq!(systems.len(), Stage::ALL.len());
    assert_eq!(systems.len(), 42);
}
