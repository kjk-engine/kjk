//! The named stages of the sim's tick (`docs/SIM.md`, section "Stages").

use sim::{Phase, Stage, scheduled_systems, stage_order};

/// One pinned stage: its ID, its phase, the system's name as `bevy_ecs`
/// reports it, and whether the system runs only on the authority.
type Pin = (&'static str, Phase, &'static str, bool);

/// The stages in tick order. A pull request that adds, removes or moves a
/// system in the tick edits this list, so the change shows in review.
const PINNED: [Pin; 49] = {
    use Phase::*;
    [
        ("session.breaks", SessionGate, "party::breaks", false),
        (
            "session.mod_mode_switch",
            SessionGate,
            "modes::mode_switch",
            false,
        ),
        (
            "session.mod_paused",
            SessionGate,
            "modes::paused_actions",
            true,
        ),
        ("input.drivers", InputResolve, "drivers::assign", true),
        ("input.minigame", InputResolve, "minigame::steer", false),
        ("input.scene_hold", InputResolve, "scene::hold", false),
        ("input.remote_launch", InputResolve, "remote::launch", true),
        ("input.hold_talkers", InputResolve, "hold_talkers", false),
        (
            "input.restrict_seats",
            InputResolve,
            "restrict_seats",
            false,
        ),
        (
            "input.ready_grenades",
            InputResolve,
            "ready_grenades",
            false,
        ),
        (
            "input.opening_doors",
            InputResolve,
            "tick_opening_doors",
            false,
        ),
        ("decide.faces", Decision, "made_faces", false),
        ("decide.minds", Decision, "minds::think", true),
        ("pre.force", PreMotion, "powers::force", false),
        ("pre.stances", PreMotion, "stances::picks", false),
        (
            "pre.feat_styles",
            PreMotion,
            "feat_styles::feat_styles",
            false,
        ),
        ("move.actors", Locomotion, "move_actors", false),
        (
            "move.remote_flight",
            Locomotion,
            "remote::flight::fly",
            false,
        ),
        ("move.remote_kit", Locomotion, "remote::kit::kit", true),
        (
            "combat.pre_reset",
            ActionCombat,
            "modes::pre_combat_reset",
            false,
        ),
        ("combat.mod", ActionCombat, "modes::mod_combat", true),
        ("combat.fire", ActionCombat, "fire", false),
        ("combat.sabers", ActionCombat, "sabers::sabers", false),
        ("combat.strikes", ActionCombat, "strikes::strikes", false),
        ("combat.grapples", ActionCombat, "grapples::grapples", true),
        ("combat.bolts", ActionCombat, "fly", false),
        ("hit.hurt", HitResolution, "hurt", false),
        ("hit.objects", HitResolution, "objects::objects", false),
        ("hit.party_combat", HitResolution, "party::combat", false),
        ("hit.falls", HitResolution, "falls::falls", true),
        ("world.interact", WorldInteract, "interact", false),
        ("world.party_ready", WorldInteract, "party::ready", false),
        (
            "world.containers",
            WorldInteract,
            "containers::containers",
            false,
        ),
        ("world.locks", WorldInteract, "locks::locks", true),
        ("world.covert", WorldInteract, "covert::covert", true),
        ("world.wander", WorldInteract, "wander", false),
        (
            "world.spawn_wanderers",
            WorldInteract,
            "spawn_wanderers",
            true,
        ),
        ("post.integrate", PostMotion, "integrate", false),
        ("post.explore", PostMotion, "charting::explore", true),
        ("post.expire", PostMotion, "expire", false),
        ("post.history", PostMotion, "history::remember", true),
        ("story.scripts", ScriptAndStory, "scripts::scripts", true),
        ("story.scene_hold", ScriptAndStory, "scene::hold", true),
        ("story.apply", ScriptAndStory, "scripts::apply::apply", true),
        (
            "story.locks_refused",
            ScriptAndStory,
            "locks::refused",
            true,
        ),
        (
            "story.free_shut_in",
            ScriptAndStory,
            "shut_in::free_shut_in",
            true,
        ),
        ("story.bars", ScriptAndStory, "bars::settle", true),
        ("story.mod_events", ScriptAndStory, "mod_events", true),
        ("story.mod_mirror", ScriptAndStory, "mod_mirror", true),
    ]
};

/// The stages that also run in a zero-time step: a paused step that carries
/// a leader, solo, companion, `[sim]` mod mode or pause-safe mod action
/// (PR 5.1). Every other stage but `session.breaks` runs only while the
/// party is running.
const ZERO_DT: [&str; 4] = [
    "session.mod_mode_switch",
    "session.mod_paused",
    "input.drivers",
    "story.mod_mirror",
];

/// The stages that run only in a zero-time step.
const ZERO_DT_ONLY: [&str; 1] = ["session.mod_paused"];

/// The stages that run only while no active `[sim]` mod replaces
/// `"combat.action"` (PR 5.1 / Phase C).
const COMBAT_ACTION: [&str; 7] = [
    "pre.stances",
    "pre.feat_styles",
    "combat.fire",
    "combat.sabers",
    "combat.strikes",
    "combat.grapples",
    "combat.bolts",
];

/// The stages after which `bevy_ecs` applies queued commands, in tick order.
/// A change to the systems' order or parameters can move these points, and
/// a moved point can change what the sim computes.
const SYNCS_AFTER: [&str; 5] = [
    "combat.fire",
    "combat.bolts",
    "world.spawn_wanderers",
    "post.expire",
    "story.apply",
];

/// The stages of the built tick schedule run in the order of `Stage::ALL`.
#[test]
fn stage_order_matches_table() {
    assert_eq!(stage_order(), Stage::ALL.to_vec());
    assert!(Stage::ALL.is_sorted(), "Stage's order is the tick's order");
}

/// Each stage's ID, phase and authority flag are the pinned ones, and each ID
/// leads back to its stage.
#[test]
fn stages_are_pinned() {
    let table: Vec<Pin> = Stage::ALL
        .iter()
        .zip(PINNED)
        .map(|(stage, (.., system, _))| (stage.id(), stage.phase(), system, stage.authority_only()))
        .collect();
    assert_eq!(table, PINNED);
    assert_eq!(Stage::ALL.len(), PINNED.len());
    for stage in Stage::ALL {
        assert_eq!(Stage::from_id(stage.id()), Some(stage));
    }
    assert_eq!(Stage::from_id("combat.nothing"), None);
}

/// The built schedule has one system for each pinned stage. Each belongs to
/// exactly one stage, has the pinned name, and runs under `on_authority`
/// exactly when its stage is authority only. The first system runs in every
/// step. The systems of `ZERO_DT` also run in zero-time steps, and the rest
/// run only while the party is running. The combat systems of
/// `COMBAT_ACTION` run only while no `[sim]` mod replaces them. The points
/// where queued commands are applied are the pinned ones.
#[test]
fn built_schedule_matches_stages() {
    let systems = scheduled_systems();
    assert_eq!(systems.len(), PINNED.len());
    let mut wrong = Vec::new();
    for (at, (system, (id, _, name, _))) in systems.iter().zip(PINNED).enumerate() {
        let Some(&stage) = system.stages.first() else {
            wrong.push(format!("system {at} ({}) has no stage", system.name));
            continue;
        };
        let checks = [
            (system.stages.len() == 1, "is in more than one stage"),
            (stage.id() == id, "is not in its pinned stage"),
            (
                system.name == name || system.name.ends_with(&format!("::{name}")),
                "does not have its pinned name",
            ),
            (
                system.on_authority == stage.authority_only(),
                "has an `on_authority` condition that differs from its stage",
            ),
            (
                system.while_running == (at > 0 && !ZERO_DT.contains(&id)),
                "has the wrong `party::running` condition",
            ),
            (
                system.while_stepping == (ZERO_DT.contains(&id) && !ZERO_DT_ONLY.contains(&id)),
                "has the wrong `party::stepping` condition",
            ),
            (
                system.while_zero_dt == ZERO_DT_ONLY.contains(&id),
                "has the wrong `party::zero_dt` condition",
            ),
            (
                system.while_combat_action == COMBAT_ACTION.contains(&id),
                "has the wrong `modes::combat_action_live` condition",
            ),
        ];
        wrong.extend(
            checks.iter().filter(|(ok, _)| !ok).map(|(_, what)| {
                format!("system {at} ({}, {:?}) {what}", system.name, system.stages)
            }),
        );
    }
    assert!(
        wrong.is_empty(),
        "schedule differs from the stages: {wrong:#?}"
    );
    let syncs: Vec<&str> = systems
        .iter()
        .flat_map(|system| {
            let id = system.stages.first().map_or("", |stage| stage.id());
            std::iter::repeat_n(id, system.syncs_after)
        })
        .collect();
    assert_eq!(syncs, SYNCS_AFTER);
}
