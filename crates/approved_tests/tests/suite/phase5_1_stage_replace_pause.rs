//! PR 5.1: `[sim]` mods that replace the game's combat and that a player can
//! turn on and off, steps in which no time passes while the party is paused,
//! and the combat outcomes a `[sim]` mod resolves itself.
//!
//! These tests need no game data.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use net::link::Config as LinkConfig;
use net::session::{Client, ClientConfig, ClientEvent, Server, ServerConfig};
use net::{NetTime, Peer};
use record::{ActionPausePolicy, ModInputKind, ModManifest, SimSection, SimStageKey};
use script_ncs::catalog::Catalog;
use sim::action::Action;
use sim::combat::{Outcome, PreResolved};
use sim::hooks::{
    ActionCtx, CompRowRef, CompWrite, ComponentDescriptor, ComponentSize, ComponentSync, DamageCtx,
    DamageMod, EffectCmds, HookKey, Hooks, LastingView, ModAction, SimModeSpec,
};
use sim::script::party::Npc;
use sim::script::{Library, Talents};
use sim::{
    Command, Guests, Kind, Level, Seat, SimId, SimWorld, Snapshot, StepReason, TickInput, TickRate,
    WorldConfig, step,
};

/// The first hook key of the mod at load index 0.
const FIRST: HookKey = HookKey {
    priority: 0,
    mod_index: 0,
    entry: 0,
};

/// The tag of a mod action that runs while the party is paused
/// (`pause_policy = "run_zero_dt"`).
const ZERO_DT_TAG: u16 = 7;
/// The tag of a mod action that waits for the resume (`pause_policy =
/// "buffer"`).
const BUFFERED_TAG: u16 = 8;

/// The `[sim]` section of a mod at load index 0 that replaces the game's
/// combat actions and its combat AI, and that a player can turn on and off.
fn combat_mode(ground_nav: bool) -> SimModeSpec {
    SimModeSpec {
        mod_index: 0,
        caps: sim::hooks::ModeCaps::COMBAT_ACTION | sim::hooks::ModeCaps::COMBAT_AI,
        ground_nav,
        switchable: true,
    }
}

fn set_mode(active: bool) -> Action {
    Action::SetModMode {
        mod_index: 0,
        active,
    }
}

fn mod_action(tag: u16, payload: Vec<u8>) -> Action {
    Action::Mod {
        mod_index: 0,
        tag,
        payload,
    }
}

/// The input of a step in which `seat` sends `actions` and no command.
fn acting(seat: Seat, actions: impl IntoIterator<Item = Action>) -> TickInput {
    let mut input = TickInput::default();
    for action in actions {
        input.act(seat, action);
    }
    input
}

/// One step on the authority at the default tick rate.
fn step_at(world: &mut SimWorld, tick: u64, input: &TickInput) -> Snapshot {
    step(
        world,
        tick,
        input,
        TickRate::default().msec(tick),
        StepReason::Authority,
    )
}

/// The blows struck, parried or deflected in `snapshot`'s fighters' events
/// after tick `since`.
fn blows_since(snapshot: &Snapshot, since: u64) -> usize {
    snapshot
        .entities
        .iter()
        .filter_map(|entity| entity.fighter.as_ref())
        .flat_map(|fighter| fighter.newest())
        .filter(|event| {
            event.tick > since
                && matches!(
                    event.result,
                    Outcome::Hit
                        | Outcome::Critical
                        | Outcome::Automatic
                        | Outcome::Parried
                        | Outcome::Deflected
                )
        })
        .count()
}

/// What a switch between the game's combat and a mod's must keep for each
/// entity: its place, its hit points and Force points, and its sheet with
/// its items.
type Kept = (
    SimId,
    [f32; 3],
    Option<(i32, i32)>,
    Option<sim::combat::Sheet>,
);

fn kept(snapshot: &Snapshot) -> Vec<Kept> {
    snapshot
        .entities
        .iter()
        .map(|entity| {
            (
                entity.id,
                entity.position,
                entity.fighter.map(|fighter| (fighter.hp, fighter.fp)),
                entity.sheet,
            )
        })
        .collect()
}

/// Writes the action's payload into the acting character's first component
/// of the mod.
struct WritePayload;

impl ModAction for WritePayload {
    fn on_action(&self, _: &ActionCtx, _: &[u8], _: &mut EffectCmds) {}

    fn on_action_with_components(
        &self,
        _: &ActionCtx,
        payload: &[u8],
        _: &[CompRowRef<'_>],
        _: &mut EffectCmds,
        writes: &mut Vec<CompWrite>,
    ) {
        writes.push(CompWrite::Set {
            comp_index: 0,
            bytes: payload.to_vec(),
        });
    }
}

/// The hooks of one mod with a `[sim]` section `mode`, an action input that
/// runs while the party is paused, and a 4-byte component that its action
/// hook writes.
fn paused_mod_hooks(mode: SimModeSpec) -> Hooks {
    let mut hooks = Hooks {
        sim_modes: vec![mode],
        components: vec![ComponentDescriptor {
            mod_id: "tactics".into(),
            component_id: "orders".into(),
            size: ComponentSize::Fixed(4),
            sync: ComponentSync::AllPeers,
            mod_index: 0,
            local_index: 0,
        }],
        ..Hooks::default()
    };
    hooks.pause_actions.insert((0, ZERO_DT_TAG));
    hooks
        .action
        .insert(FIRST, Box::new(WritePayload))
        .expect("one action hook");
    hooks
}

fn manifest(engine_api: &str, body: &str) -> Result<ModManifest, String> {
    ModManifest::from_toml(&format!(
        "[mod]\nid = \"tactics\"\nname = \"Tactics\"\nversion = \"0.1.0\"\ngame = \"tsl\"\nengine_api = \"{engine_api}\"\n\n{body}\n"
    ))
}

/// A mod named `id` whose `[sim]` section replaces `replaces` and is
/// switchable or not.
fn sim_mod(id: &str, replaces: &str, switchable: bool) -> record::SolvedMod {
    let toml = format!(
        "[mod]\nid = \"{id}\"\nname = \"{id}\"\nversion = \"0.1.0\"\ngame = \"tsl\"\nengine_api = \"0.3\"\n\n[capabilities]\nsim_replace = true\n\n[sim]\nreplaces = [{replaces}]\nswitchable = {switchable}\n"
    );
    record::SolvedMod {
        manifest: ModManifest::from_toml(&toml).expect("valid mod.toml"),
        root: std::path::PathBuf::from("."),
        profile_index: None,
    }
}

const TACTICS: &str = r#"
[capabilities]
sim_replace = true
inputs = true

[sim]
replaces = ["decide.combat_ai", "combat.action"]
locomotion_mode = "ground_nav"
switchable = true
mode_title = "Tactical combat"

[inputs.end_turn]
name = "End Turn"
kind = "action"
tag = 3
pause_policy = "run_zero_dt"

[inputs.queue]
name = "Queue Order"
kind = "action"
tag = 4

[inputs.wait]
name = "Wait"
kind = "action"
tag = 5
pause_policy = "resume"
"#;

/// A `[sim]` section and the three pause policies parse. An older mod's
/// `during_pause = true` reads as `"run_zero_dt"`. Each way to get the
/// section or a policy wrong is refused with a message that names it. A
/// profile refuses two mods that replace the same stage unless both are
/// switchable, and the co-op digest of the mods' inputs covers the
/// sections. (proposed 2026-12-08, awaiting approval)
#[test]
fn sim_manifest_parses_and_conflicts_are_refused() {
    approved_tests::init_stage_plugins();
    let parsed = manifest("0.3", TACTICS).expect("the tactics mod parses");
    assert!(parsed.capabilities.sim_replace);
    assert_eq!(
        parsed.sim,
        Some(SimSection {
            replaces: vec![SimStageKey::CombatAction, SimStageKey::DecideCombatAi],
            locomotion_mode: record::LocomotionMode::GroundNav,
            switchable: true,
            mode_title: Some("Tactical combat".into()),
        })
    );
    let policies: Vec<(&str, ModInputKind)> = parsed
        .inputs
        .iter()
        .map(|input| (input.id.as_str(), input.kind.clone()))
        .collect();
    assert_eq!(
        policies,
        vec![
            (
                "end_turn",
                ModInputKind::Action {
                    tag: 3,
                    pause_policy: ActionPausePolicy::RunZeroDt,
                },
            ),
            (
                "queue",
                ModInputKind::Action {
                    tag: 4,
                    pause_policy: ActionPausePolicy::BufferUntilResume,
                },
            ),
            (
                "wait",
                ModInputKind::Action {
                    tag: 5,
                    pause_policy: ActionPausePolicy::ResumeAndStep,
                },
            ),
        ]
    );
    let older = manifest(
        "0.1",
        "[capabilities]\ninputs = true\n\n[inputs.inspect]\nname = \"Inspect\"\nkind = \"action\"\ntag = 9\nduring_pause = true\n",
    )
    .expect("an older mod with during_pause parses");
    assert_eq!(
        older.inputs[0].kind,
        ModInputKind::Action {
            tag: 9,
            pause_policy: ActionPausePolicy::RunZeroDt,
        }
    );

    let sim = |table: &str| format!("[capabilities]\nsim_replace = true\n\n[sim]\n{table}\n");
    let input = |keys: &str| {
        format!("[capabilities]\ninputs = true\n\n[inputs.go]\nname = \"Go\"\n{keys}\n")
    };
    let refused = [
        (
            "0.3",
            "[sim]\nreplaces = [\"combat.action\"]\n".to_string(),
            "`capabilities.sim_replace` is not true",
        ),
        (
            "0.3",
            "[capabilities]\nsim_replace = true\n".to_string(),
            "no `[sim]` section",
        ),
        (
            "0.2",
            sim("replaces = [\"combat.action\"]"),
            "needs `[mod].engine_api = \"0.3\"`",
        ),
        ("0.3", sim("replaces = [\"combat.dance\"]"), "unknown stage"),
        (
            "0.3",
            sim("replaces = [\"combat.action\", \"combat.action\"]"),
            "twice",
        ),
        ("0.3", sim("replaces = []"), "at least one stage"),
        (
            "0.3",
            sim("replaces = [\"combat.action\"]\nlocomotion_mode = \"swim\""),
            "`[sim].locomotion_mode` must be",
        ),
        (
            "0.3",
            sim("replaces = [\"combat.action\"]\nturns = 3"),
            "unknown key `turns`",
        ),
        (
            "0.2",
            input("kind = \"action\"\ntag = 1\npause_policy = \"resume\""),
            "pause_policy` needs `[mod].engine_api",
        ),
        (
            "0.3",
            input("kind = \"action\"\ntag = 1\npause_policy = \"resume\"\nduring_pause = true"),
            "cannot set both",
        ),
        (
            "0.3",
            input("kind = \"action\"\ntag = 1\npause_policy = \"later\""),
            "must be \"buffer\", \"run_zero_dt\" or \"resume\"",
        ),
        (
            "0.3",
            input("kind = \"held\"\npause_policy = \"resume\""),
            "cannot set `pause_policy`",
        ),
    ];
    for (engine_api, body, wanted) in refused {
        let error = manifest(engine_api, &body).expect_err(&body);
        assert!(error.contains(wanted), "{body}: {error}");
    }

    let action = "\"combat.action\"";
    let both = "\"combat.action\", \"decide.combat_ai\"";
    let ai = "\"decide.combat_ai\"";
    for (mods, clash) in [
        ([("blitz", action, false), ("tactics", both, false)], true),
        ([("blitz", action, true), ("tactics", both, false)], true),
        ([("blitz", action, true), ("tactics", both, true)], false),
        ([("blitz", action, false), ("tactics", ai, false)], false),
    ] {
        let solved: Vec<_> = mods
            .iter()
            .map(|&(id, replaces, switchable)| sim_mod(id, replaces, switchable))
            .collect();
        let resolved = session::mod_hooks::resolve_inputs(&solved);
        if clash {
            let error = resolved.expect_err("two mods replace combat.action");
            assert!(
                error.contains("blitz")
                    && error.contains("tactics")
                    && error.contains("\"combat.action\""),
                "{error}"
            );
        } else {
            let inputs = resolved.expect("no stage is replaced twice at once");
            let indices: Vec<u16> = inputs.sim_modes.iter().map(|spec| spec.mod_index).collect();
            assert_eq!(indices, vec![0, 1]);
            assert!(inputs.has_sim_inputs());
        }
    }
    let digest = |switchable: bool| {
        session::mod_hooks::resolve_inputs(&[sim_mod("tactics", both, switchable)])
            .expect("one sim mod")
            .digest()
    };
    assert_ne!(digest(true), digest(false));
}

/// A switchable `[sim]` mod that is turned off leaves a fight exactly as
/// the unmodded game plays it. Turned on in the middle of the fight while
/// the game is paused, it stops the game's own blows and keeps every
/// character's place, hit points, Force points and items. Only the first
/// player can turn it on or off. Turned off again, the game's combat goes
/// on. The list of mods turned on is in the snapshot but not in its
/// first-party hash. (proposed 2026-12-08, awaiting approval)
#[test]
fn switching_a_sim_mode_mid_combat_keeps_the_fight_state() {
    approved_tests::init_stage_plugins();
    let (level, start) = sim_probes::timing::crowd(6, true, 0);
    let mut plain = SimWorld::from_snapshot(&start, level.clone()).expect("unmodded world");
    let mut modded = SimWorld::from_snapshot(&start, level).expect("modded world");
    modded.set_hooks(Hooks {
        sim_modes: vec![combat_mode(false)],
        ..Hooks::default()
    });
    let idle = TickInput::default();
    let mut tick = start.tick;
    let fighting = loop {
        tick += 1;
        let unmodded = step_at(&mut plain, tick, &idle);
        let off = step_at(&mut modded, tick, &idle);
        assert_eq!(
            off.first_party_hash(),
            unmodded.first_party_hash(),
            "tick {tick}"
        );
        if blows_since(&off, start.tick) > 0 {
            break off;
        }
        assert!(tick < start.tick + 4000, "the crowd never fought");
    };
    assert!(!modded.active_sim_modes().stage_replaced("combat.action"));

    tick += 1;
    let paused = step_at(&mut modded, tick, &acting(Seat(0), [Action::Break]));
    assert_eq!(paused.paused_by, Some(Seat(0)));
    // A second player cannot turn the mode on: the step stays paused and
    // runs nothing.
    tick += 1;
    let refused = step_at(&mut modded, tick, &acting(Seat(1), [set_mode(true)]));
    assert!(refused.active_sim_modes.is_empty());
    tick += 1;
    let switched = step_at(&mut modded, tick, &acting(Seat(0), [set_mode(true)]));
    assert_eq!(switched.active_sim_modes, vec![0]);
    assert_eq!(switched.time_ms, fighting.time_ms);
    assert_eq!(kept(&switched), kept(&paused));
    assert_eq!(switched.goods, paused.goods);
    let modes = modded.active_sim_modes();
    assert!(modes.is_mode_active(0));
    assert!(modes.stage_replaced("combat.action") && modes.stage_replaced("decide.combat_ai"));
    assert_eq!(modes.locomotion_mode(), sim::LocomotionMode::JaDefault);
    let mut unlisted = switched.clone();
    unlisted.active_sim_modes.clear();
    assert_eq!(unlisted.first_party_hash(), switched.first_party_hash());
    assert_ne!(unlisted.hash(), switched.hash());

    tick += 1;
    let resumed = step_at(&mut modded, tick, &acting(Seat(0), [Action::Resume]));
    assert_eq!(resumed.paused_by, None);
    let replaced_from = tick;
    let mut last = resumed;
    for _ in 0..500 {
        tick += 1;
        last = step_at(&mut modded, tick, &idle);
    }
    assert_eq!(blows_since(&last, replaced_from), 0);
    let hit_points = |snapshot: &Snapshot| -> Vec<Option<i32>> {
        snapshot
            .entities
            .iter()
            .map(|entity| entity.fighter.map(|fighter| fighter.hp))
            .collect()
    };
    assert_eq!(hit_points(&last), hit_points(&switched));

    tick += 1;
    let restored = step_at(&mut modded, tick, &acting(Seat(0), [set_mode(false)]));
    assert!(restored.active_sim_modes.is_empty());
    assert!(!modded.active_sim_modes().stage_replaced("combat.action"));
    let restored_from = tick;
    let fought_again = (0..4000).any(|_| {
        tick += 1;
        blows_since(&step_at(&mut modded, tick, &idle), restored_from) > 0
    });
    assert!(fought_again, "the game's combat never came back");
}

/// While the first player has paused the game, 20 steps that each carry a
/// leader change, a solo mode change, a mode switch, a mod action that runs
/// during a pause and one that waits for the resume move no time and no
/// character. Each step changes the leader, the solo mode, the mode and the
/// mod's component on the character the first player leads, as its actions
/// say. The action that waits for the resume
/// never runs. (proposed 2026-12-08, awaiting approval)
#[test]
fn paused_zero_dt_steps_change_orders_without_moving_time() {
    approved_tests::init_stage_plugins();
    // The party's orders run only in a level with scripts, as the games'
    // levels have.
    let (level, _) = sim_probes::timing::crowd(5, false, 0);
    let level = level.with_scripts(Library::new(
        Catalog::default(),
        BTreeMap::new(),
        Talents::default(),
    ));
    let config = WorldConfig {
        seats: 4,
        ..WorldConfig::one_seat()
    };
    let mut world = SimWorld::new(config, level).expect("the crowd's world");
    world.set_hooks(paused_mod_hooks(combat_mode(true)));
    let start = world.snapshot();
    let host = start.body(Seat(0)).expect("the first player's body").id;
    let companion = start
        .entities
        .iter()
        .find(|entity| entity.fighter.is_some() && !matches!(entity.kind, Kind::Avatar(_)))
        .expect("the crowd's soldier")
        .id;
    let mut state = world.script_state().clone();
    state.party.available.insert(
        0,
        Npc {
            template: "crowd".into(),
            object: Some(companion.0),
            kept: None,
            template_data: None,
        },
    );
    state.party.members.push(0);
    world.set_script_state(state);

    let mut tick = start.tick + 1;
    let paused = step_at(&mut world, tick, &acting(Seat(0), [Action::Break]));
    assert_eq!(paused.paused_by, Some(Seat(0)));
    // A paused step that carries only an action that waits for the resume
    // runs nothing.
    tick += 1;
    let waiting = step_at(
        &mut world,
        tick,
        &acting(Seat(0), [mod_action(BUFFERED_TAG, vec![0xEE; 4])]),
    );
    assert_eq!(waiting.time_ms, paused.time_ms);
    assert_eq!(world.mod_components().get(0, host), None);

    for i in 0..20u8 {
        let on = i % 2 == 0;
        let lead = if on { companion } else { host };
        let mut input = acting(
            Seat(0),
            [
                mod_action(ZERO_DT_TAG, vec![i; 4]),
                mod_action(BUFFERED_TAG, vec![0xEE; 4]),
                Action::Lead(lead),
                Action::Solo(on),
                set_mode(on),
            ],
        );
        input.insert(
            Seat(0),
            Command {
                forward: 127,
                ..Command::default()
            },
        );
        tick += 1;
        let after = step_at(&mut world, tick, &input);
        assert_eq!(after.tick, tick);
        assert_eq!(after.time_ms, paused.time_ms, "step {i}");
        assert_eq!(after.paused_by, Some(Seat(0)));
        assert_eq!(kept(&after), kept(&paused), "step {i}");
        // The leader view hand-over applies immediately during the zero-dt
        // pause instead of leaking into `scripts.changes`, carrying the first
        // seat's view across every leader switch.
        let expected_view = paused
            .get(host)
            .and_then(|entity| entity.player)
            .map(|player| player.view);
        let after_view = after
            .get(lead)
            .and_then(|entity| entity.player)
            .map(|player| player.view);
        assert_eq!(after_view, expected_view, "step {i} leader view hand-over");
        // The mod action acts through the character the first player leads
        // after the step's leader change.
        assert_eq!(world.mod_components().get(0, lead), Some(&[i; 4][..]));
        assert_eq!(after.leading, on.then_some(companion));
        assert_eq!(after.solo, on);
        assert_eq!(after.active_sim_modes, if on { vec![0] } else { vec![] });
        let wanted = if on {
            sim::LocomotionMode::GroundNav
        } else {
            sim::LocomotionMode::JaDefault
        };
        assert_eq!(world.active_sim_modes().locomotion_mode(), wanted);
    }

    tick += 1;
    let resumed = step_at(&mut world, tick, &acting(Seat(0), [Action::Resume]));
    assert_eq!(resumed.paused_by, None);
    assert!(resumed.time_ms > paused.time_ms);
}

/// A blow a `[sim]` mod resolved itself goes through the game's damage
/// pipeline. A hit deals the mod's damage, which the mods' damage hooks
/// then scale. A miss and a dodge deal none, run no damage hook, and are
/// kept as the target's event and as the attacker's last attack result.
/// The events survive a snapshot's encoding. (proposed 2026-12-08, awaiting
/// approval)
#[test]
fn pre_resolved_blows_reach_the_damage_pipeline() {
    approved_tests::init_stage_plugins();
    let (level, start) = sim_probes::timing::crowd(5, true, 0);
    let mut world = SimWorld::from_snapshot(&start, level).expect("the crowd's world");
    let calls = Arc::new(Mutex::new(0u32));
    let seen = Arc::clone(&calls);
    let mut hooks = Hooks::default();
    let doubling = move |_: &DamageCtx, _: &[LastingView], acc: &mut DamageMod| {
        *seen.lock().expect("lock") += 1;
        acc.scale_percent(200);
    };
    hooks
        .damage
        .insert(FIRST, Box::new(doubling))
        .expect("one damage hook");
    world.set_hooks(hooks);
    let attacker = start.body(Seat(0)).expect("the first player's body").id;
    let target = start
        .entities
        .iter()
        .find(|entity| entity.fighter.is_some() && !matches!(entity.kind, Kind::Avatar(_)))
        .expect("the crowd's Jedi")
        .id;
    let hp = |snapshot: &Snapshot| {
        snapshot
            .entities
            .iter()
            .find(|entity| entity.id == target)
            .and_then(|entity| entity.fighter)
            .expect("the target fights")
            .hp
    };

    let mut tick = start.tick;
    let mut before = start.clone();
    for (outcome, taken, hooked) in [
        (Outcome::Hit, 1400, 1),
        (Outcome::Miss, 0, 0),
        (Outcome::Dodged, 0, 0),
    ] {
        world.queue_pre_resolved(
            attacker,
            target,
            PreResolved {
                damage: 7,
                damage_type: Some(0),
                delivery: None,
                outcome,
                weapon_like: true,
                triggers_shields: false,
                stages_death: false,
                scales_difficulty: false,
                mitigated: false,
                shield_drain: 0,
                first_attack: false,
                off_hand: false,
            },
        );
        *calls.lock().expect("lock") = 0;
        tick += 1;
        let after = step_at(&mut world, tick, &TickInput::default());
        assert_eq!(hp(&before) - hp(&after), taken, "{outcome:?}");
        assert_eq!(*calls.lock().expect("lock"), hooked, "{outcome:?}");
        let event = after
            .entities
            .iter()
            .find(|entity| entity.id == target)
            .and_then(|entity| entity.fighter)
            .and_then(|fighter| {
                fighter
                    .newest()
                    .find(|event| event.tick == tick && event.by == Some(attacker))
                    .copied()
            })
            .expect("the blow is the target's event");
        assert_eq!((event.result, event.damage), (outcome, taken));
        let last = world
            .script_state()
            .last
            .get(&(attacker.0, sim::script::last::ATTACK_RESULT))
            .copied();
        assert_eq!(last, Some(outcome as u32));
        // A miss or dodge must not clobber the last damage dealt on the target
        // (`GetDamageDealtByType`) from the earlier landing hit.
        assert_eq!(
            world
                .script_state()
                .last
                .get(&(target.0, sim::script::last::DAMAGE_DEALT))
                .copied(),
            Some(14),
            "{outcome:?} must preserve last damage dealt"
        );
        assert_eq!(
            world
                .script_state()
                .last
                .get(&(target.0, sim::script::last::DAMAGE_TYPES))
                .copied(),
            Some(1),
            "{outcome:?} must preserve last damage type"
        );
        let decoded = Snapshot::decode(&after.encode()).expect("the snapshot decodes");
        assert_eq!(decoded, after);
        before = after;
    }
}

/// The host and one guest over the in-process loopback, the guest joined.
struct Pair {
    world: SimWorld,
    level: Level,
    server: Server,
    client: Client,
    host: Peer,
    guest: Peer,
    now_us: u64,
    tick: u64,
}

impl Pair {
    fn new(hooks: Hooks) -> Pair {
        let level = approved_tests::arena();
        let mut world = SimWorld::new(
            WorldConfig {
                seed: 7,
                seats: 2,
                wanderers: 0,
                guests: Guests::Avatars,
                ..WorldConfig::one_seat()
            },
            level.clone(),
        )
        .expect("the arena");
        world.set_hooks(hooks);
        let initial = world.snapshot();
        let credentials = |name: &str| net::handshake::Credentials {
            build: "phase5-1".into(),
            rules_edition: 0,
            combat_modes: Vec::new(),
            sync_capable: false,
            games: Vec::new(),
            name: name.into(),
            reconnect: None,
            client_mods: net::handshake::ClientModsSummary::default(),
            target: Default::default(),
        };
        let link = LinkConfig::default();
        let host = Peer::Local(0);
        let mut server = Server::new(
            ServerConfig {
                seats: 2,
                rate: TickRate::default(),
                every: 2,
                link,
                load_wait_us: 30_000_000,
                secret: [0x51; 32],
                join_key: None,
                credentials: credentials("host"),
                stances: Vec::new(),
                collision: 0,
                quorum_percent: 100,
            },
            net::session::msg::LevelRequest::Stage(level.id()),
        );
        server.in_process(host);
        server.stepped(NetTime(0), &TickInput::default(), &initial);
        let client = Client::connect(
            credentials("guest"),
            host,
            0x5151,
            NetTime(0),
            ClientConfig {
                link,
                rejoin_us: 0,
                ..ClientConfig::default()
            },
        )
        .expect("the guest connects");
        let mut pair = Pair {
            world,
            level,
            server,
            client,
            host,
            guest: Peer::Local(1),
            now_us: 0,
            tick: initial.tick,
        };
        for _ in 0..24 {
            pair.now_us += 8_000;
            pair.pump();
            if pair.client.seat().is_some() && pair.client.next_tick().is_some() {
                return pair;
            }
        }
        panic!("the guest never joined");
    }

    fn now(&self) -> NetTime {
        NetTime(self.now_us)
    }

    /// Moves every packet both ways until none is left, and returns what
    /// the guest heard.
    fn pump(&mut self) -> Vec<ClientEvent> {
        let now = self.now();
        let mut events = Vec::new();
        for _ in 0..16 {
            let mut moved = false;
            while let Some((_, packet)) = self.client.poll_transmit(now) {
                self.server.receive(now, self.guest, &packet);
                moved = true;
            }
            while let Some((to, packet)) = self.server.poll_transmit(now) {
                if to == self.guest {
                    self.client.receive(now, self.host, &packet);
                    moved = true;
                }
            }
            while let Some(event) = self.client.poll_event() {
                if let ClientEvent::NeedLevel(_) = event {
                    self.client.provide_level(now, Ok(self.level.clone()));
                    moved = true;
                } else {
                    events.push(event);
                }
            }
            while self.server.poll_event().is_some() {}
            if !moved {
                break;
            }
        }
        events
    }

    /// The host steps `input` and tells the server.
    fn step(&mut self, input: &TickInput) -> Snapshot {
        self.tick += 1;
        self.now_us += 8_000;
        let snapshot = step_at(&mut self.world, self.tick, input);
        self.server.stepped(self.now(), input, &snapshot);
        self.pump();
        snapshot
    }

    /// The server holds its world after the newest step, as the game does
    /// on every frame of a pause, and the guest hears it.
    fn hold(&mut self) -> Vec<ClientEvent> {
        self.server.hold();
        self.pump()
    }
}

/// In co-op, the host steps a paused game once for the first player's mode
/// switch and mod action that runs during a pause. The guest then holds on
/// that step's snapshot. Its time is the time the pause began, and it
/// lists the mode turned on. (proposed 2026-12-08, awaiting approval)
#[test]
fn paused_zero_dt_step_reaches_the_guest_with_time_frozen() {
    approved_tests::init_stage_plugins();
    let mut pair = Pair::new(paused_mod_hooks(combat_mode(false)));
    for _ in 0..4 {
        pair.step(&TickInput::default());
    }
    let paused = pair.step(&acting(Seat(0), [Action::Break]));
    assert_eq!(paused.paused_by, Some(Seat(0)));
    let heard = pair.hold();
    assert!(
        heard.iter().any(
            |event| matches!(event, ClientEvent::Held { tick: Some(at) } if *at == paused.tick)
        ),
        "{heard:?}"
    );

    // The host steps once for the actions that pass the pause, then holds
    // again (`Solo::resume_waiting`, `Solo::hold`).
    let now = pair.now();
    pair.server.release(now);
    pair.pump();
    let zero_dt = pair.step(&acting(
        Seat(0),
        [set_mode(true), mod_action(ZERO_DT_TAG, vec![9; 4])],
    ));
    assert_eq!(zero_dt.tick, paused.tick + 1);
    assert_eq!(zero_dt.time_ms, paused.time_ms);
    assert_eq!(zero_dt.active_sim_modes, vec![0]);
    let host = zero_dt.body(Seat(0)).expect("the host's body").id;
    assert_eq!(pair.world.mod_components().get(0, host), Some(&[9; 4][..]));
    let heard = pair.hold();
    assert!(
        heard.iter().any(
            |event| matches!(event, ClientEvent::Held { tick: Some(at) } if *at == zero_dt.tick)
        ),
        "{heard:?}"
    );
    let shown = pair
        .client
        .predicted()
        .expect("the guest shows the held step");
    assert_eq!(shown.tick, zero_dt.tick);
    assert_eq!(shown.time_ms, paused.time_ms);
    assert_eq!(shown.paused_by, Some(Seat(0)));
    assert_eq!(shown.active_sim_modes, vec![0]);
    assert_eq!(shown.hash(), zero_dt.hash());
}

/// When `"decide.combat_ai"` is not replaced, `Engine::leaves_talent_to_chooser`
/// intercepts a generic AI combat script's (`k_def_combend01`) feat talent and
/// downgrades it to a plain attack so the real-time chooser picks the line.
/// Once an active `[sim]` mod replaces `"decide.combat_ai"`, generic combat
/// scripts queue their combat talents directly (`docs/rtwp-cleanroom-spec.md`
/// §1.4). (proposed 2026-12-09, awaiting approval)
#[test]
fn combat_ai_replacement_lets_generic_ai_queue_talents_directly() {
    approved_tests::init_stage_plugins();
    use fmt_odyssey::ncs::{Const, Op};
    use script_ncs::vm::ObjectId;
    use sim::module::{ObjectData, Placement};
    use sim::script::Pending;
    use sim::script::actions::{Action as QueuedAction, Use};

    const FLURRY: u16 = 11;
    const AI_CATALOG: &str = "\
// 0
object GetFirstPC();
// 1
talent TalentFeat(int nFeat);
// 2
void ActionUseTalentOnObject(talent tChosenTalent, object oTarget);
";
    // `k_def_combend01` is in `data/ai_generic_scripts.txt`:
    // ActionUseTalentOnObject(TalentFeat(11), GetFirstPC());
    let mut asm = script_ncs::probes::Asm::default();
    asm.op(Op::Action {
        routine: 0,
        args: 0,
    })
    .op(Op::Const(Const::Int(i32::from(FLURRY))))
    .op(Op::Action {
        routine: 1,
        args: 1,
    })
    .op(Op::Action {
        routine: 2,
        args: 2,
    })
    .op(Op::Retn);
    let library = Library::new(
        Catalog::parse(AI_CATALOG).expect("AI catalog parses"),
        BTreeMap::from([("k_def_combend01".into(), asm.build())]),
        Talents::default(),
    );

    let proving = approved_tests::proving_ground();
    let mut data = (**proving.module().expect("proving ground module")).clone();
    let mut sheet = sim::combat::Sheet::commoner();
    sheet.feats.insert(FLURRY);
    let mut foe = ObjectData::unknown("probe_ai_foe", [2.0, 0.0, 0.0], 0.0);
    foe.sheet = Some(sheet);
    foe.scripts
        .push(("ScriptEndRound".into(), "k_def_combend01".into()));
    data.placements.push(Placement::Own(foe));
    let level = proving.with_module(data).with_scripts(library);

    let mut world = SimWorld::new(WorldConfig::one_seat(), level).expect("world");
    world.set_hooks(Hooks {
        sim_modes: vec![combat_mode(false)],
        ..Hooks::default()
    });
    let snap = world.snapshot();
    let pc = snap.body(Seat(0)).expect("pc").id;
    let foe_id = snap
        .entities
        .iter()
        .find(|entity| entity.fighter.is_some() && !matches!(entity.kind, Kind::Avatar(_)))
        .expect("enemy creature")
        .id;

    let run_ai = |world: &mut SimWorld, tick: &mut u64| {
        let mut state = world.script_state().clone();
        state.actions.remove(&foe_id.0);
        let mut pending = Pending::new("k_def_combend01", ObjectId(foe_id.0));
        pending.ai = true;
        state.pending.push_back(pending);
        world.set_script_state(state);
        *tick += 1;
        step_at(world, *tick, &TickInput::default());
        world
            .script_state()
            .actions
            .get(&foe_id.0)
            .and_then(|queue| queue.first())
            .map(|queued| queued.action.clone())
    };

    let mut tick = snap.tick;
    // Mode off: `leaves_talent_to_chooser` downgrades Flurry to a plain attack.
    assert!(!world.active_sim_modes().combat_ai_replaced());
    let off_action = run_ai(&mut world, &mut tick);
    assert!(
        matches!(
            off_action,
            Some(QueuedAction::Attack { target, .. }) if target == ObjectId(pc.0)
        ),
        "expected chooser downgrade to plain Attack when mode is off, got {off_action:?}"
    );

    // Turn `"decide.combat_ai"` replacement on: generic AI queues the Flurry talent directly.
    tick += 1;
    step_at(&mut world, tick, &acting(Seat(0), [set_mode(true)]));
    assert!(world.active_sim_modes().combat_ai_replaced());
    let on_action = run_ai(&mut world, &mut tick);
    assert!(
        matches!(
            on_action,
            Some(QueuedAction::Talent {
                talent: Use::Feat(FLURRY),
                target,
            }) if target == ObjectId(pc.0)
        ),
        "expected direct Talent(Feat(FLURRY)) when decide.combat_ai is replaced, got {on_action:?}"
    );
}

/// Equipping, unequipping and weapon-set swapping run while the party is
/// paused in a zero-time step: the clock stays frozen, both `entity.sheet` and
/// `snapshot.goods` reflect the new gear immediately, ownership refusals still
/// notify the guest, and no character moves. (proposed 2026-12-09, awaiting
/// approval)
#[test]
fn paused_zero_dt_equip_and_weapon_swap_update_sheet_and_goods_without_moving_time() {
    approved_tests::init_stage_plugins();
    use sim::combat::sheet::{Blaster, Delivery, Guards, Weapon, build};
    use sim::inventory::{Catalog as ItemCatalog, ItemFacts, PARTY, slots};
    use sim::module::{ObjectData, Placement};
    use sim::notice::Notice;

    let weapon = |template: &str, base: u16, delivery: Delivery| -> ItemFacts {
        let held = Weapon {
            base_item: base,
            delivery,
            build: build::ONE_HANDED,
            ..Weapon::UNARMED
        };
        ItemFacts {
            tag: template.into(),
            base_item: base,
            slots: 1 << slots::RIGHT_WEAPON,
            weapon: Some(held),
            bare: Some(held),
            cost: 100,
            ..ItemFacts::plain(template)
        }
    };
    let mut robe = ItemFacts {
        tag: "robe".into(),
        base_item: 85,
        slots: 1 << slots::BODY,
        cost: 100,
        ..ItemFacts::plain("robe")
    };
    robe.guards = Guards {
        immunity: std::array::from_fn(|row| if row == 0 { 20 } else { 0 }),
        ..Guards::default()
    };
    let items = ItemCatalog::new([
        weapon("sword", 1, Delivery::Melee),
        weapon("blaster", 2, Delivery::Blaster(Blaster::Pistol)),
        robe,
    ]);
    let library =
        Library::new(Catalog::default(), BTreeMap::new(), Talents::default()).with_items(items);

    let proving = approved_tests::proving_ground();
    let mut data = (**proving.module().expect("proving ground module")).clone();
    let mut ally = ObjectData::unknown("probe_ally", [1.5, 0.0, 0.0], 0.0);
    ally.sheet = Some(sim::combat::Sheet::commoner());
    data.placements.push(Placement::Own(ally));
    let level = proving.with_module(data).with_scripts(library);

    let mut world = SimWorld::new(
        WorldConfig {
            seats: 2,
            ..WorldConfig::one_seat()
        },
        level,
    )
    .expect("world");
    let start = world.snapshot();
    let host = start.body(Seat(0)).expect("host").id;
    let companion = start
        .entities
        .iter()
        .find(|entity| entity.fighter.is_some() && !matches!(entity.kind, Kind::Avatar(_)))
        .expect("companion")
        .id;

    let mut state = world.script_state().clone();
    state.party.available.insert(
        0,
        Npc {
            template: "probe_ally".into(),
            object: Some(companion.0),
            kept: None,
            template_data: None,
        },
    );
    state.party.members.push(0);
    let catalog = world.level().scripts().expect("scripts").items().clone();
    let sword = state
        .make_item(&catalog, "sword", PARTY, 1, None)
        .expect("sword")
        .0;
    let blaster = state
        .make_item(&catalog, "blaster", PARTY, 1, None)
        .expect("blaster")
        .0;
    let robe = state
        .make_item(&catalog, "robe", PARTY, 1, None)
        .expect("robe")
        .0;
    world.set_script_state(state);

    let mut tick = start.tick + 1;
    let paused = step_at(&mut world, tick, &acting(Seat(0), [Action::Break]));
    assert_eq!(paused.paused_by, Some(Seat(0)));

    // Equip sword (set 1) + blaster (set 2) on host, and robe on companion while paused.
    tick += 1;
    let equipped = step_at(
        &mut world,
        tick,
        &acting(
            Seat(0),
            [
                Action::Equip {
                    item: sword,
                    slot: slots::RIGHT_WEAPON,
                },
                Action::Equip {
                    item: blaster,
                    slot: slots::RIGHT_WEAPON_2,
                },
                Action::EquipOn {
                    who: companion.0,
                    item: robe,
                    slot: slots::BODY,
                },
            ],
        ),
    );
    assert_eq!(equipped.time_ms, paused.time_ms);
    assert_eq!(equipped.paused_by, Some(Seat(0)));
    let host_weapon = |snap: &Snapshot| {
        snap.get(host)
            .and_then(|e| e.sheet)
            .and_then(|s| s.weapons[0])
            .map(|w| w.base_item)
    };
    let worn = |snap: &Snapshot, holder: u32, slot: u8| {
        snap.goods.items.iter().find_map(|&(id, ref item)| {
            (item.holder == holder && item.slot == Some(slot)).then_some(id)
        })
    };
    assert_eq!(host_weapon(&equipped), Some(1));
    assert_eq!(
        equipped
            .get(companion)
            .and_then(|e| e.sheet)
            .map(|s| s.guards.immunity[0]),
        Some(20)
    );
    assert_eq!(worn(&equipped, host.0, slots::RIGHT_WEAPON), Some(sword));
    assert_eq!(
        worn(&equipped, host.0, slots::RIGHT_WEAPON_2),
        Some(blaster)
    );
    assert_eq!(worn(&equipped, companion.0, slots::BODY), Some(robe));

    // Swap weapon sets while paused: sword <-> blaster immediately, zero dt.
    tick += 1;
    let swapped = step_at(&mut world, tick, &acting(Seat(0), [Action::SwitchWeapons]));
    assert_eq!(swapped.time_ms, paused.time_ms);
    assert_eq!(host_weapon(&swapped), Some(2));
    assert_eq!(worn(&swapped, host.0, slots::RIGHT_WEAPON), Some(blaster));
    assert_eq!(worn(&swapped, host.0, slots::RIGHT_WEAPON_2), Some(sword));

    // Unequip active weapon while paused: returns to party inventory, zero dt.
    tick += 1;
    let unequipped = step_at(
        &mut world,
        tick,
        &acting(Seat(0), [Action::Unequip(slots::RIGHT_WEAPON)]),
    );
    assert_eq!(unequipped.time_ms, paused.time_ms);
    assert_eq!(host_weapon(&unequipped), None);
    assert_eq!(worn(&unequipped, host.0, slots::RIGHT_WEAPON), None);
    assert!(unequipped.goods.carried(PARTY).any(|(id, _)| id == blaster));

    // Guest seat 1 cannot dress the host's undriven companion while paused.
    let _ = world.take_notices();
    tick += 1;
    let refused = step_at(
        &mut world,
        tick,
        &acting(
            Seat(1),
            [Action::UnequipFrom {
                who: companion.0,
                slot: slots::BODY,
            }],
        ),
    );
    assert_eq!(refused.time_ms, paused.time_ms);
    assert_eq!(worn(&refused, companion.0, slots::BODY), Some(robe));
    assert!(
        world
            .take_notices()
            .contains(&(Seat(1), Notice::NotYours { by: None }))
    );
}

/// A Form chosen while the game is paused (`Action::Form`) is taken at once,
/// with no time passing, and its line is told once. It goes to the character
/// the player controls at that moment. A change of leader later in the same
/// pause does not move it to the new leader. A Form the character does not know
/// changes nothing.
#[test]
fn paused_form_is_taken_at_once_by_the_character_then_controlled() {
    approved_tests::init_stage_plugins();
    use sim::combat::{Sheet, forms};
    use sim::module::{ObjectData, Placement};
    use sim::notice::Notice;

    let knowing = |mut sheet: Sheet, known: &[u16]| {
        for &form in known {
            sheet.powers.insert(form);
        }
        sheet
    };
    let proving = approved_tests::proving_ground();
    let mut data = (**proving.module().expect("proving ground module")).clone();
    let mut ally = ObjectData::unknown("probe_ally", [1.5, 0.0, 0.0], 0.0);
    ally.sheet = Some(knowing(Sheet::commoner(), &[forms::ATARU]));
    data.placements.push(Placement::Own(ally));
    let library = Library::new(Catalog::default(), BTreeMap::new(), Talents::default());
    let level = proving.with_module(data).with_scripts(library);
    let mut world = SimWorld::new(
        WorldConfig {
            sheet: knowing(Sheet::dev_jedi(), &[forms::SHII_CHO, forms::SORESU]),
            ..WorldConfig::one_seat()
        },
        level,
    )
    .expect("world");
    let start = world.snapshot();
    let host = start.body(Seat(0)).expect("host").id;
    let companion = (start.entities.iter())
        .find(|entity| entity.fighter.is_some() && !matches!(entity.kind, Kind::Avatar(_)))
        .expect("companion")
        .id;
    let mut state = world.script_state().clone();
    state.party.available.insert(
        0,
        Npc {
            template: "probe_ally".into(),
            object: Some(companion.0),
            kept: None,
            template_data: None,
        },
    );
    state.party.members.push(0);
    world.set_script_state(state);

    let mut tick = start.tick;
    let mut act = |action: Action| {
        tick += 1;
        let after = step_at(&mut world, tick, &acting(Seat(0), [action]));
        (after, world.take_notices())
    };
    let form = |snap: &Snapshot, who: SimId| snap.get(who).and_then(|e| e.sheet).map(|s| s.form);
    let line = |form: u16| (Seat(0), Notice::Line(forms::initiated(form)));
    let (paused, _) = act(Action::Break);
    let (none, ally_none) = (form(&paused, host), form(&paused, companion));

    // The player's own character takes it, and the other one does not.
    let (own, told) = act(Action::Form(forms::SORESU));
    assert_eq!(form(&own, host), Some(forms::SORESU), "was {none:?}");
    assert_eq!(form(&own, companion), ally_none);
    assert_eq!(told, [line(forms::SORESU)]);

    // The companion is led next. It knows Ataru and not Soresu.
    act(Action::Lead(companion));
    let (unknown, told) = act(Action::Form(forms::SORESU));
    assert_eq!(form(&unknown, companion), ally_none);
    assert_eq!(told, []);
    let (led, told) = act(Action::Form(forms::ATARU));
    assert_eq!(form(&led, companion), Some(forms::ATARU));
    assert_eq!(form(&led, host), Some(forms::SORESU));
    assert_eq!(told, [line(forms::ATARU)]);
    assert_eq!(led.time_ms, paused.time_ms);
    assert_eq!(led.paused_by, Some(Seat(0)));

    // Both keep their Forms once the game runs on.
    let (resumed, _) = act(Action::Resume);
    assert_eq!(form(&resumed, host), Some(forms::SORESU));
    assert_eq!(form(&resumed, companion), Some(forms::ATARU));
}
