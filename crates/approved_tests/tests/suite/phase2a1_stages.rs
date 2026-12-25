//! The named stages of the sim's tick (`docs/SIM.md`, section "Stages").

use std::collections::BTreeSet;
use std::sync::Arc;

use sim::{Phase, SimPlugin, Stage, scheduled_systems_with, stage_order_with};

fn action_only_plugins() -> Arc<[Arc<dyn SimPlugin>]> {
    Arc::from([Arc::new(combat_action::CombatActionPlugin) as Arc<dyn SimPlugin>])
}

/// One pinned stage: its ID, its phase, the system's name as `bevy_ecs`
/// reports it, and whether the system runs only on the authority.
type Pin = (&'static str, Phase, &'static str, bool);

/// The stages in tick order. A pull request that adds, removes or moves a
/// system in the tick edits this list, so the change shows in review.
const PINNED: [Pin; 62] = {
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
        (
            "input.vehicle_seats",
            InputResolve,
            "craft_seats::vehicle_seats",
            true,
        ),
        (
            "input.vehicle_controls",
            InputResolve,
            "craft_stages::vehicle_controls",
            false,
        ),
        ("decide.faces", Decision, "made_faces", false),
        ("decide.minds", Decision, "minds::think", true),
        (
            "decide.vehicle_pilots",
            Decision,
            "craft_pilots::vehicle_pilots",
            true,
        ),
        ("pre.force", PreMotion, "powers::force", false),
        ("pre.stances", PreMotion, "stances::picks", false),
        (
            "pre.feat_styles",
            PreMotion,
            "feat_styles::feat_styles",
            false,
        ),
        (
            "move.space_frames",
            Locomotion,
            "craft_stages::space_frames",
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
            "move.vehicle_steer",
            Locomotion,
            "craft_pilots::vehicle_steer",
            false,
        ),
        ("move.vehicles", Locomotion, "craft_stages::vehicles", false),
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
        (
            "combat.vehicle_weapons",
            ActionCombat,
            "craft_guns::vehicle_weapons",
            false,
        ),
        ("hit.hurt", HitResolution, "hurt", false),
        ("hit.objects", HitResolution, "objects::objects", false),
        ("hit.party_combat", HitResolution, "party::combat", false),
        ("hit.falls", HitResolution, "falls::falls", true),
        (
            "hit.vehicles",
            HitResolution,
            "craft_guns::vehicle_hits",
            false,
        ),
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
        (
            "post.vehicle_systems",
            PostMotion,
            "craft_stages::vehicle_systems",
            false,
        ),
        ("post.attach", PostMotion, "craft_stages::attach", false),
        (
            "post.space_crossings",
            PostMotion,
            "craft_stages::space_crossings",
            false,
        ),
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
        (
            "story.space_travel",
            ScriptAndStory,
            "craft_stages::space_travel",
            true,
        ),
        ("story.mod_systems", ScriptAndStory, "mod_systems", true),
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
/// `"combat.action"` (PR 5.1 / Phase C). `combat.bolts` stays live across all
/// modes so lobbed Classic grenades and cutscene bolts still fly and detonate.
const COMBAT_ACTION: [&str; 6] = [
    "pre.stances",
    "pre.feat_styles",
    "combat.fire",
    "combat.sabers",
    "combat.strikes",
    "combat.grapples",
];

/// The four combat stages grouped under a single `modes::combat_action_live`
/// parent set.
const ACTION_COMBAT_BLOCK: [&str; 4] = [
    "combat.fire",
    "combat.sabers",
    "combat.strikes",
    "combat.grapples",
];

/// The stages after which `bevy_ecs` applies queued commands, in tick order.
/// A change to the systems' order or parameters can move these points, and
/// a moved point can change what the sim computes.
const SYNCS_AFTER: [&str; 8] = [
    "input.vehicle_controls",
    "decide.vehicle_pilots",
    "combat.fire",
    "combat.bolts",
    "combat.vehicle_weapons",
    "world.spawn_wanderers",
    "post.expire",
    "story.apply",
];

/// The stages of the built tick schedule run in the order of `Stage::ALL`,
/// both with built-in plugins and without real-time combat plugins.
#[test]
fn stage_order_matches_table() {
    approved_tests::init_stage_plugins();
    assert_eq!(
        stage_order_with(&action_only_plugins()),
        Stage::ALL.to_vec()
    );
    assert!(Stage::ALL.is_sorted(), "Stage's order is the tick's order");

    let classic_plugin: Arc<[Arc<dyn SimPlugin>]> =
        Arc::from([Arc::new(combat_rtwp::ClassicCombatPlugin) as Arc<dyn SimPlugin>]);
    for classic_only in [stage_order_with(&[]), stage_order_with(&classic_plugin)] {
        assert!(
            classic_only.is_sorted(),
            "Classic-only schedule preserves Stage::ALL order"
        );
        assert!(
            classic_only.contains(&Stage::CombatFire) && classic_only.contains(&Stage::CombatBolts),
            "Classic-only schedule keeps cutscene fire and bolt fallback stages"
        );
        assert!(
            !classic_only.contains(&Stage::PreStances)
                && !classic_only.contains(&Stage::PreFeatStyles),
            "Classic-only schedule omits real-time stance and feat-style stages"
        );
    }
}

/// Each stage's ID, phase and authority flag are the pinned ones, and each ID
/// leads back to its stage.
#[test]
fn stages_are_pinned() {
    approved_tests::init_stage_plugins();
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
    approved_tests::init_stage_plugins();
    let systems = scheduled_systems_with(&action_only_plugins());
    assert_eq!(systems.len(), PINNED.len());
    let mut wrong = Vec::new();
    let mut running_groups = BTreeSet::new();
    let mut stepping_groups = BTreeSet::new();
    let mut zero_dt_groups = BTreeSet::new();
    let mut action_block_groups = BTreeSet::new();
    let mut pre_action_groups = BTreeSet::new();
    for (at, (system, (id, _, name, _))) in systems.iter().zip(PINNED).enumerate() {
        let Some(&stage) = system.stages.first() else {
            wrong.push(format!("system {at} ({}) has no stage", system.name));
            continue;
        };
        let expect_running = at > 0 && !ZERO_DT.contains(&id);
        let expect_stepping = ZERO_DT.contains(&id) && !ZERO_DT_ONLY.contains(&id);
        let expect_zero_dt = ZERO_DT_ONLY.contains(&id);
        let expect_combat_action = COMBAT_ACTION.contains(&id);
        if expect_running {
            match system.running_group {
                Some(group) => {
                    running_groups.insert(group);
                }
                None => wrong.push(format!("system {at} ({id}) is not in a running parent set")),
            }
        }
        if expect_stepping {
            match system.stepping_group {
                Some(group) => {
                    stepping_groups.insert(group);
                }
                None => wrong.push(format!("system {at} ({id}) is not in a stepping set")),
            }
        }
        if expect_zero_dt {
            match system.zero_dt_group {
                Some(group) => {
                    zero_dt_groups.insert(group);
                }
                None => wrong.push(format!("system {at} ({id}) is not in a zero_dt set")),
            }
        }
        if expect_combat_action {
            match system.combat_action_group {
                Some(group) => {
                    if ACTION_COMBAT_BLOCK.contains(&id) {
                        action_block_groups.insert(group);
                    } else {
                        pre_action_groups.insert(group);
                    }
                }
                None => wrong.push(format!(
                    "system {at} ({id}) is not in a combat_action_live set"
                )),
            }
        }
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
                system.while_running == expect_running,
                "has the wrong `party::running` condition",
            ),
            (
                system.while_stepping == expect_stepping,
                "has the wrong `party::stepping` condition",
            ),
            (
                system.while_zero_dt == expect_zero_dt,
                "has the wrong `party::zero_dt` condition",
            ),
            (
                system.while_combat_action == expect_combat_action,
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
    assert_eq!(
        running_groups.len(),
        1,
        "all 56 running stages must share one parent set for once-per-tick evaluation"
    );
    assert_eq!(
        stepping_groups.len(),
        3,
        "each of the 3 stepping stages checks `party::stepping` right before it runs"
    );
    assert_eq!(
        zero_dt_groups.len(),
        1,
        "the zero_dt stage checks its own condition"
    );
    assert_eq!(
        action_block_groups.len(),
        1,
        "all 4 action combat stages must share one parent set for once-per-tick evaluation"
    );
    assert_eq!(
        pre_action_groups.len(),
        2,
        "PreStances and PreFeatStyles each use their own combat_action_live condition"
    );
    assert!(
        action_block_groups.is_disjoint(&pre_action_groups),
        "PreStances and PreFeatStyles must not share the 4-stage action combat parent set"
    );
    let syncs: Vec<&str> = systems
        .iter()
        .flat_map(|system| {
            let id = system.stages.first().map_or("", |stage| stage.id());
            std::iter::repeat_n(id, system.syncs_after)
        })
        .collect();
    assert_eq!(syncs, SYNCS_AFTER);

    // Without real-time combat plugins (Classic-only build), fallback cutscene
    // fire and bolt systems fill `combat.fire` and `combat.bolts`, keeping the
    // relative stage order and command-flush points intact.
    let classic_systems = scheduled_systems_with(&[]);
    let mut classic_wrong = Vec::new();
    let mut seen_fire = false;
    let mut seen_bolts = false;
    for (at, system) in classic_systems.iter().enumerate() {
        let Some(&stage) = system.stages.first() else {
            classic_wrong.push(format!(
                "classic system {at} ({}) has no stage",
                system.name
            ));
            continue;
        };
        let id = stage.id();
        let expect_running = at > 0 && !ZERO_DT.contains(&id);
        let expect_stepping = ZERO_DT.contains(&id) && !ZERO_DT_ONLY.contains(&id);
        let expect_zero_dt = ZERO_DT_ONLY.contains(&id);
        let expect_combat_action = COMBAT_ACTION.contains(&id);
        if id == "combat.fire" {
            seen_fire = true;
            if !system.name.ends_with("::cutscene_combat::fire") {
                classic_wrong.push(format!(
                    "classic combat.fire has unexpected system {}",
                    system.name
                ));
            }
        }
        if id == "combat.bolts" {
            seen_bolts = true;
            if !system.name.ends_with("::cutscene_combat::fly") {
                classic_wrong.push(format!(
                    "classic combat.bolts has unexpected system {}",
                    system.name
                ));
            }
        }
        if system.stages.len() != 1
            || system.on_authority != stage.authority_only()
            || system.while_running != expect_running
            || system.while_stepping != expect_stepping
            || system.while_zero_dt != expect_zero_dt
            || system.while_combat_action != expect_combat_action
        {
            classic_wrong.push(format!(
                "classic system {at} ({}, {:?}) conditions mismatch",
                system.name, system.stages
            ));
        }
    }
    assert!(
        seen_fire,
        "classic schedule must register cutscene_combat::fire"
    );
    assert!(
        seen_bolts,
        "classic schedule must register cutscene_combat::fly"
    );
    assert!(
        classic_wrong.is_empty(),
        "classic schedule differs from expectations: {classic_wrong:#?}"
    );
    let classic_syncs: Vec<&str> = classic_systems
        .iter()
        .flat_map(|system| {
            let id = system.stages.first().map_or("", |stage| stage.id());
            std::iter::repeat_n(id, system.syncs_after)
        })
        .collect();
    assert_eq!(classic_syncs, SYNCS_AFTER);
}

/// Adding `ClassicCombatPlugin` inserts its three ECS systems into
/// `ModModeSwitch`, `ModPausedActions`, and `ModCombat` plus the post-plugin
/// finish system at the end of `ModCombat`, with the same stage conditions,
/// parent sets, and sync points.
#[test]
fn built_schedule_with_classic_plugin_pins_systems_and_syncs() {
    approved_tests::init_stage_plugins();
    let plugins = approved_tests::stage_plugins();
    let order = stage_order_with(&plugins);
    assert!(
        order.is_sorted(),
        "Stage order stays monotonic with Classic"
    );

    let systems = scheduled_systems_with(&plugins);
    assert_eq!(systems.len(), PINNED.len() + 4);

    let in_stage = |stage: Stage| -> Vec<_> {
        systems
            .iter()
            .filter(|s| s.stages.as_slice() == [stage])
            .collect()
    };

    let mode_switch = in_stage(Stage::ModModeSwitch);
    assert_eq!(mode_switch.len(), 2);
    assert!(mode_switch[0].name.ends_with("::modes::mode_switch"));
    assert!(mode_switch[1].name.ends_with("::on_mode_change_system"));
    assert_eq!(
        mode_switch[1].on_authority,
        Stage::ModModeSwitch.authority_only()
    );
    assert!(!mode_switch[1].while_running);
    assert!(mode_switch[1].while_stepping);
    assert!(!mode_switch[1].while_zero_dt);
    assert!(!mode_switch[1].while_combat_action);
    assert!(mode_switch[1].stepping_group.is_some());
    assert_eq!(mode_switch[1].stepping_group, mode_switch[0].stepping_group);
    assert_eq!(mode_switch[1].running_group, None);
    assert_eq!(mode_switch[1].zero_dt_group, None);
    assert_eq!(mode_switch[1].combat_action_group, None);

    let paused = in_stage(Stage::ModPausedActions);
    assert_eq!(paused.len(), 2);
    assert!(paused[0].name.ends_with("::modes::paused_actions"));
    assert!(paused[1].name.ends_with("::paused_actions_system"));
    assert_eq!(
        paused[1].on_authority,
        Stage::ModPausedActions.authority_only()
    );
    assert!(!paused[1].while_running);
    assert!(!paused[1].while_stepping);
    assert!(paused[1].while_zero_dt);
    assert!(!paused[1].while_combat_action);
    assert!(paused[1].zero_dt_group.is_some());
    assert_eq!(paused[1].zero_dt_group, paused[0].zero_dt_group);
    assert_eq!(paused[1].running_group, None);
    assert_eq!(paused[1].stepping_group, None);
    assert_eq!(paused[1].combat_action_group, None);

    let mod_combat = in_stage(Stage::ModCombat);
    assert_eq!(mod_combat.len(), 3);
    assert!(mod_combat[0].name.ends_with("::modes::mod_combat"));
    assert!(mod_combat[1].name.ends_with("::mod_combat_system"));
    assert!(mod_combat[2].name.ends_with("::modes::finish_mod_combat"));
    for extra in [&mod_combat[1], &mod_combat[2]] {
        assert_eq!(extra.on_authority, Stage::ModCombat.authority_only());
        assert!(extra.while_running);
        assert!(!extra.while_stepping);
        assert!(!extra.while_zero_dt);
        assert!(!extra.while_combat_action);
        assert!(extra.running_group.is_some());
        assert_eq!(extra.running_group, mod_combat[0].running_group);
        assert_eq!(extra.stepping_group, None);
        assert_eq!(extra.zero_dt_group, None);
        assert_eq!(extra.combat_action_group, None);
    }

    let syncs: Vec<&str> = systems
        .iter()
        .flat_map(|system| {
            let id = system.stages.first().map_or("", |stage| stage.id());
            std::iter::repeat_n(id, system.syncs_after)
        })
        .collect();
    assert_eq!(syncs, SYNCS_AFTER);
}
