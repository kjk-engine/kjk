//! Optional Jedi Academy tests: session JA policy, sim-level Classic lock,
//! Action-save reconciliation, Classic timing/RNG parity across animation
//! tables, replay `NOJA` round-trip, and protocol v22 lobby/welcome fields.

use std::sync::{Arc, Mutex};

use net::session::msg::{Message, Welcome};
use session::lobby::{Collision, Lobby};
use session::odyssey_anim::JaAssets;
use sim::action::Action;
use sim::combat::Sheath;
use sim::combat::force::PendingCast;
use sim::combat::grab::Grapple;
use sim::combat::saber::blades::{Posed, Shown};
use sim::combat::sheet::Sheet;
use sim::hooks::{
    CombatStepCtx, CombatTickHook, HookKey, Hooks, ModHooks, ModeCaps, SimCmdDealCombatBlow,
    SimCmdUseConsumable, SimModeSpec, SimV7Host, ValidatedSimCmd, consumable_flags, sim_cmd,
};
use sim::motion::{Anim, AnimInfo, AnimTable, motion_flags};
use sim::skeleton::{Playback, Played};
use sim::{
    CellId, Command, Level, Place, Recorder, Recording, Save, Seat, SimId, SimWorld, Snapshot,
    Stash, Stashed, StepReason, TickInput, TickRate, WorldConfig, step,
};

const DT_MS: u32 = 16;

fn step_at(world: &mut SimWorld, tick: u64, input: &TickInput) -> Snapshot {
    step(world, tick, input, DT_MS, StepReason::Authority)
}

fn distorted_anims() -> AnimTable {
    AnimTable::from_lookup(|name| {
        let frames = if name.contains("PAIN") {
            3
        } else if name.contains("DEATH") {
            60
        } else {
            45
        };
        Some(AnimInfo {
            first_frame: 1,
            frames,
            frame_lerp: 35,
            feet: Some([[0.0, 6.0], [0.0, -6.0]]),
            looping: false,
        })
    })
}

fn arena_level(anims: AnimTable, odyssey_only: bool) -> Level {
    Level::new(
        "optional-ja-test",
        Arc::new(collision::BoxWorld::floor(16.0, 0.0, 1.0)),
        Arc::new(anims),
    )
    .with_stage_plugins(approved_tests::stage_plugins())
    .with_friendly_fire(sim::combat::FriendlyFire::Full)
    .with_combat_modes(combat_builtin::combat_modes())
    .with_odyssey_only(odyssey_only)
}

struct CmdQueueMod {
    specs: Vec<SimModeSpec>,
    queued: Mutex<Vec<ValidatedSimCmd>>,
}

struct CmdQueueHook(Arc<CmdQueueMod>);

impl CombatTickHook for CmdQueueHook {
    fn combat_tick(&self, _ctx: &CombatStepCtx, host: &mut dyn SimV7Host) {
        let pending: Vec<_> = self.0.queued.lock().unwrap().drain(..).collect();
        for cmd in pending {
            let _ = host.emit_sim_cmd(0, cmd);
        }
    }
}

struct ArcCmdQueueMod(Arc<CmdQueueMod>);

impl ModHooks for ArcCmdQueueMod {
    fn hooks(&self) -> Hooks {
        let mut hooks = Hooks {
            sim_modes: self.0.specs.clone(),
            ..Hooks::default()
        };
        hooks
            .combat_tick
            .insert(
                HookKey {
                    priority: 0,
                    mod_index: 0,
                    entry: 0,
                },
                Box::new(CmdQueueHook(Arc::clone(&self.0))),
            )
            .unwrap();
        hooks
    }

    fn digest(&self) -> [u8; 32] {
        [0xAA; 32]
    }

    fn sim_modes(&self) -> &[SimModeSpec] {
        &self.0.specs
    }
}

#[test]
fn ja_policy_plan_for_respects_force_stand_in() {
    assert_eq!(JaAssets::plan_for(true, true, false), JaAssets::Installed);
    assert_eq!(JaAssets::plan_for(true, true, true), JaAssets::StandIn);
    assert_eq!(JaAssets::plan_for(false, true, false), JaAssets::StandIn);
    assert_eq!(JaAssets::plan_for(true, false, true), JaAssets::Missing);
    assert_eq!(JaAssets::plan_for(false, false, false), JaAssets::Missing);
}

#[test]
fn odyssey_only_locks_classic_and_reconciles_action_save() {
    approved_tests::init_stage_plugins();
    let modes = combat_builtin::combat_modes();
    let expected_versions = modes.mode_versions();

    // 1. Start in an Action-mode world and advance past tick 0 with residual
    //    JA/real-time state (pain_until, saber.out_until, no Classic active).
    let action_level = arena_level(AnimTable::stand_in(), false);
    assert_eq!(
        action_level.combat_modes().mode_versions(),
        expected_versions
    );
    let mut action_world = SimWorld::new(
        WorldConfig {
            seats: 1,
            sheet: Sheet::dev_soldier(),
            ..WorldConfig::one_seat()
        },
        action_level,
    )
    .expect("action world");
    let mut action_snap = step_at(&mut action_world, 1, &TickInput::default());
    assert!(action_snap.tick > 0);
    assert!(action_snap.active_sim_modes.is_empty());
    if let Some(fighter) = action_snap.entities[0].fighter.as_mut() {
        fighter.pain_until = action_snap.time_ms + 900;
        fighter.saber.out_until = action_snap.time_ms + 5000;
    }

    // 2. Load that Action-mode snapshot into an odyssey_only level.
    let odyssey_level = arena_level(AnimTable::stand_in(), true);
    // Registry versions stay identical so co-op Credentials::combat_modes match.
    assert_eq!(
        odyssey_level.combat_modes().mode_versions(),
        expected_versions
    );
    let mut locked_world = SimWorld::from_snapshot(&action_snap, odyssey_level)
        .expect("load action save into odyssey_only level");
    assert!(
        locked_world
            .active_sim_modes()
            .caps
            .contains(ModeCaps::COMBAT_ACTION),
        "Classic must be fixed active immediately on load"
    );
    assert!(
        locked_world.active_sim_modes().ground_nav,
        "ground_nav must be active immediately on load"
    );
    let reconciled = locked_world.snapshot();
    let fighter = reconciled.entities[0].fighter.expect("seat 0 fighter");
    assert_eq!(fighter.pain_until, 0, "residual pain_until must be swept");
    assert_eq!(
        fighter.saber.out_until, 0,
        "residual saber.out_until must be swept"
    );

    // 3. Attempting to toggle Classic off via Action::SetModMode must be refused.
    let mut toggle = TickInput::default();
    toggle.act(
        Seat(0),
        Action::SetModMode {
            mod_index: combat_rtwp::MOD_INDEX,
            active: false,
        },
    );
    step_at(&mut locked_world, 2, &toggle);
    assert!(
        locked_world
            .active_sim_modes()
            .caps
            .contains(ModeCaps::COMBAT_ACTION),
        "odyssey_only session must refuse switching out of Classic"
    );
    assert!(locked_world.active_sim_modes().ground_nav);
    assert!(
        locked_world
            .snapshot()
            .active_sim_modes
            .contains(&combat_rtwp::MOD_INDEX),
        "JA-free snapshot must record the locked Classic mode index"
    );
}

#[test]
fn ja_free_save_and_area_transition_do_not_retrigger_reconcile() {
    approved_tests::init_stage_plugins();

    // 1. Start a JA-free world and advance past tick 0.
    let level_a = arena_level(AnimTable::stand_in(), true);
    let mut world = SimWorld::new(
        WorldConfig {
            seats: 1,
            sheet: Sheet::dev_soldier(),
            ..WorldConfig::one_seat()
        },
        level_a,
    )
    .expect("ja-free world");
    let mut snap = step_at(&mut world, 1, &TickInput::default());
    assert!(
        snap.active_sim_modes.contains(&combat_rtwp::MOD_INDEX),
        "JA-free world must serialize its locked Classic mode into snapshots"
    );
    // Stamp a sentinel value that `reconcile_odyssey_load` would wipe if it misfired.
    if let Some(fighter) = snap.entities[0].fighter.as_mut() {
        fighter.saber.out_until = snap.time_ms + 4000;
    }

    // 2. Reload into another JA-free level (area transition / JA-free save load / late join).
    let level_b = arena_level(AnimTable::stand_in(), true);
    let mut reloaded = SimWorld::from_snapshot(&snap, level_b).expect("reload JA-free snapshot");
    let reloaded_snap = reloaded.snapshot();
    assert!(
        reloaded_snap
            .active_sim_modes
            .contains(&combat_rtwp::MOD_INDEX)
    );
    assert_eq!(
        reloaded_snap.entities[0].fighter.unwrap().saber.out_until,
        snap.time_ms + 4000,
        "reconcile_odyssey_load must not re-run for JA-free saves or area transitions"
    );

    // 3. Loading a JA-free save on a JA-owning machine keeps Classic active.
    let ja_level = arena_level(AnimTable::stand_in(), false);
    let ja_world =
        SimWorld::from_snapshot(&snap, ja_level).expect("load JA-free save on JA machine");
    assert!(
        ja_world
            .active_sim_modes()
            .caps
            .contains(ModeCaps::COMBAT_ACTION),
        "JA-free save loaded on a JA machine must stay in Classic"
    );
}

/// A module that the party left keeps its characters as they were. When the
/// combat mode changes, the moves of the old mode end there too, so that no
/// character is in the middle of one when the party comes back. That
/// includes a Force power of Classic combat whose cast point is still to
/// come. Without a change of the mode, the module left stays exactly the
/// same. (proposed 2026-12-22, awaiting approval)
#[test]
fn a_module_left_follows_a_change_of_the_combat_mode() {
    approved_tests::init_stage_plugins();
    let play_classic = |world: &mut SimWorld, tick, active| {
        let mut input = TickInput::default();
        let mod_index = combat_rtwp::MOD_INDEX;
        input.act(Seat(0), Action::SetModMode { mod_index, active });
        step_at(world, tick, &input);
        step_at(world, tick + 1, &TickInput::default())
    };
    // Whether the save is made without Jedi Academy, whether it is made in
    // Classic, whether it loads without Jedi Academy, whether the player then
    // switches between Classic and real-time combat, and whether the moves of
    // the old mode end.
    for (saved_without, saved_in_classic, loaded_without, switches, ends) in [
        (false, false, true, false, true),
        (false, false, false, true, true),
        (false, true, false, true, true),
        (false, false, false, false, false),
        (true, true, true, false, false),
    ] {
        let case = format!("{saved_without} {saved_in_classic} {loaded_without} {switches}");
        let level = arena_level(AnimTable::stand_in(), saved_without);
        let mut world = SimWorld::new(WorldConfig::one_seat(), level).expect("a world");
        let mut snapshot = play_classic(&mut world, 1, saved_in_classic);
        let mut held = snapshot.entities[0];
        held.id = SimId(4000);
        let holder = SimId(4001);
        let fighter = held.fighter.as_mut().expect("a fighter");
        fighter.grapple = Some(Grapple {
            partner: holder,
            ..Grapple::BLANK
        });
        fighter.force.gripped_by = Some(holder);
        fighter.force.pending_cast = Some(PendingCast::BLANK);
        fighter.sheath = Sheath::Holstered;
        fighter.saber.out_until = snapshot.time_ms + 5000;
        held.player.as_mut().expect("a movement state").flags |= motion_flags::CARRIED;
        snapshot.stash = Stash::new(vec![Stashed {
            place: Place {
                game: "tsl".into(),
                module: "102per".into(),
                digest: [0x55; 32],
                players: 1,
                cell: CellId(7),
            },
            entities: vec![held],
            spawned: Vec::new(),
            roster: None,
            mod_components: Vec::new(),
            authority_components: Vec::new(),
            awaited: Vec::new(),
        }]);

        let level = arena_level(AnimTable::stand_in(), loaded_without);
        let mut world = SimWorld::from_snapshot(&snapshot, level).expect("loads");
        if switches {
            play_classic(&mut world, 3, !saved_in_classic);
        }
        let classic = world.active_sim_modes().caps;
        let plays_classic = saved_in_classic != ends;
        assert_eq!(
            classic.contains(ModeCaps::COMBAT_ACTION),
            plays_classic,
            "{case}"
        );
        let left = world.snapshot().stash.to_vec().remove(0).entities.remove(0);
        if !ends {
            assert_eq!(left, held, "{case}");
            continue;
        }
        let fighter = left.fighter.expect("a fighter");
        assert_eq!(fighter.grapple, None, "{case}");
        assert_eq!(fighter.force.gripped_by, None, "{case}");
        assert_eq!(fighter.force.pending_cast, None, "{case}");
        assert_eq!(fighter.sheath, Sheath::Fight, "{case}");
        // Only real-time combat has the timer that keeps a weapon out.
        assert_eq!(fighter.saber.out_until == 0, plays_classic, "{case}");
        let flags = left.player.expect("a movement state").flags;
        assert_eq!(flags & motion_flags::CARRIED, 0, "{case}");
    }
}

/// A save made with Jedi Academy records which frames of its skeleton each
/// character played. A session without Jedi Academy has no skeleton, and kjk
/// crashed when it drew such a frame. The load therefore drops every pose
/// there. A level that has the frames keeps them. (proposed and approved
/// 2026-12-22)
#[test]
fn a_save_made_with_jedi_academy_loads_without_its_poses() {
    approved_tests::init_stage_plugins();
    let mut world = SimWorld::new(
        WorldConfig::one_seat(),
        arena_level(AnimTable::stand_in(), false),
    )
    .expect("world with Jedi Academy");
    let mut snapshot = step_at(&mut world, 1, &TickInput::default());
    let shown = Some(Shown {
        anim: Anim::BOTH_STAND1,
        flip: false,
        playback: Playback {
            start_frame: 100,
            end_frame: 120,
            speed: 1.0,
            start_ms: 0,
            looping: false,
            blend: None,
        },
        plays: Played::OWN,
    });
    let posed = Posed {
        legs: shown,
        torso: shown,
    };
    let pose_of = |snapshot: &Snapshot| snapshot.entities[0].fighter.expect("seat 0 fighter").pose;
    snapshot.entities[0]
        .fighter
        .as_mut()
        .expect("seat 0 fighter")
        .pose = posed;

    let mut fitted = snapshot.clone();
    fitted.fit_stances(&[], &[], 200);
    assert_eq!(pose_of(&fitted), posed, "the level owns the frames");

    let without = arena_level(AnimTable::stand_in(), true);
    let save = Save {
        hz: TickRate::default().hz(),
        level: without.id(),
        snapshot,
        script: world.script_state().clone(),
        stances: world.stance_ids(),
        power_labels: world.power_labels(),
        feat_labels: world.feat_labels(),
        mods: world.saved_mods(),
    };
    let mut loaded = save
        .world(&without, 1, None)
        .expect("the save loads without Jedi Academy");
    assert_eq!(pose_of(&loaded.snapshot()), Posed::default());
}

#[test]
fn lock_odyssey_mode_specs_keeps_only_one_combat_mode() {
    let mut specs = vec![
        SimModeSpec {
            mod_index: 0,
            caps: ModeCaps::COMBAT_ACTION | ModeCaps::KOTOR_RIG,
            ground_nav: true,
            switchable: true,
        },
        SimModeSpec {
            mod_index: 2,
            caps: ModeCaps::COMBAT_ACTION | ModeCaps::KOTOR_RIG,
            ground_nav: true,
            switchable: true,
        },
        SimModeSpec {
            mod_index: 3,
            caps: ModeCaps::KOTOR_HUD,
            ground_nav: false,
            switchable: true,
        },
    ];
    let locked = sim::hooks::lock_odyssey_mode_specs(&mut specs);
    assert_eq!(locked, Some(0));
    assert_eq!(specs.len(), 2);
    assert_eq!(specs[0].mod_index, 0);
    assert!(!specs[0].switchable);
    assert_eq!(specs[1].mod_index, 3);
    assert!(specs[1].switchable);
}

#[test]
fn classic_timing_parity_across_anim_tables() {
    approved_tests::init_stage_plugins();
    let run = |anims: AnimTable| {
        let mod_impl = Arc::new(CmdQueueMod {
            specs: vec![SimModeSpec {
                mod_index: 0,
                caps: ModeCaps::COMBAT_ACTION | ModeCaps::COMBAT_AI,
                ground_nav: true,
                switchable: true,
            }],
            queued: Mutex::new(Vec::new()),
        });
        let level = arena_level(anims, true)
            .with_mods(Some(Arc::new(ArcCmdQueueMod(Arc::clone(&mod_impl)))));
        let mut sheet = Sheet::dev_soldier();
        sheet.max_hp = 200;
        let mut world = SimWorld::new(
            WorldConfig {
                seats: 2,
                sheet,
                ..WorldConfig::one_seat()
            },
            level,
        )
        .expect("classic world");
        let start = world.snapshot();
        let attacker = start.body(Seat(0)).expect("seat 0").id;
        let target = start.body(Seat(1)).expect("seat 1").id;
        let initial_hp = start.get(target).and_then(|e| e.fighter).unwrap().hp;

        let mut last = start;
        for tick in 1..=60 {
            if tick == 4 {
                // Unstaged damage blow (flags = 0 -> stages_death = false): exercises
                // the JA pain-flinch branch if it were not suppressed under Classic.
                mod_impl
                    .queued
                    .lock()
                    .unwrap()
                    .push(ValidatedSimCmd::DealCombatBlow(SimCmdDealCombatBlow {
                        kind: sim_cmd::DEAL_COMBAT_BLOW,
                        flags: 0,
                        attacker: attacker.0,
                        target: target.0,
                        damage: 35,
                        roll_bonus: 10,
                        target_dc: 5,
                        damage_type: u8::MAX,
                        outcome: 1, // Outcome::Hit
                        delivery: 0,
                        roll_d20: 15,
                        shield_drain: 0,
                        pad: 0,
                        reserved: [0; 3],
                    }));
            }
            if tick == 10 {
                // Real grenade throw -> ballistic Bolt -> Source::Blast explosion.
                mod_impl
                    .queued
                    .lock()
                    .unwrap()
                    .push(ValidatedSimCmd::UseConsumable(SimCmdUseConsumable {
                        kind: sim_cmd::USE_CONSUMABLE,
                        flags: consumable_flags::FREE_ACTION,
                        actor: attacker.0,
                        target: target.0,
                        item_id: 0,
                        spell_row: 87, // Frag Grenade
                        pad: 0,
                    }));
            }
            let mut input = TickInput::default();
            input.insert(Seat(0), Command::default());
            input.insert(Seat(1), Command::default());
            last = step_at(&mut world, tick, &input);
            let tgt = last.get(target).and_then(|e| e.fighter).unwrap();
            assert_eq!(
                tgt.pain_until, 0,
                "Classic must never trigger JA pain_until flinch (tick {tick})"
            );
        }
        let final_hp = last.get(target).and_then(|e| e.fighter).unwrap().hp;
        assert!(
            final_hp < initial_hp,
            "target must have actually taken damage ({final_hp} < {initial_hp})"
        );
        last
    };

    let stand_in = run(AnimTable::stand_in());
    let distorted = run(distorted_anims());
    assert_eq!(
        stand_in.hash(),
        distorted.hash(),
        "Classic snapshot hash (including authority RNG and entity state) must match across animation tables"
    );
}

/// A recording without ticks of a session in the arena. The session is free
/// of Jedi Academy when `odyssey_only` is true.
pub(crate) fn empty_recording(odyssey_only: bool) -> Recording {
    let level = arena_level(AnimTable::stand_in(), odyssey_only);
    let mut world = SimWorld::new(WorldConfig::one_seat(), level.clone()).expect("world");
    let start = world.snapshot();
    Recorder::new(60, start.clone(), &level, 60, Vec::new()).finish(&start)
}

#[test]
fn replay_ja_free_tag_roundtrip() {
    approved_tests::init_stage_plugins();
    for odyssey_only in [false, true] {
        let recording = empty_recording(odyssey_only);
        assert_eq!(recording.ja_free, odyssey_only);
        let bytes = recording.encode();
        let decoded = Recording::decode(&bytes).expect("decode recording");
        assert_eq!(decoded.ja_free, odyssey_only);
    }
}

#[test]
fn lobby_and_welcome_protocol_v22_roundtrip() {
    let welcome = Welcome {
        seat: Seat(1),
        seats: 3,
        hz: 60,
        every: 2,
        tick: 42,
        epoch: 1,
        token: 0xdead_beef,
        stances: false,
        collision: 0,
        allow_client_mods: true,
        ja_assets: false,
        host_target: net::wire::PeerTarget::current(),
    };
    let bytes = Message::Welcome(welcome).to_bytes();
    match Message::decode(&bytes).expect("decode welcome") {
        Message::Welcome(decoded) => assert_eq!(decoded, welcome),
        other => panic!("expected Welcome, got {other:?}"),
    }

    let mut lobby = Lobby::new("Host".into(), "advanced".into(), Collision::Limited);
    lobby.ja_assets = false;
    lobby.slots[0].as_mut().unwrap().has_ja = true;
    assert!(lobby.join_at_with_peer(
        1,
        "GuestNoJa".into(),
        sim::PlayerId::NONE,
        Vec::new(),
        false,
    ));
    assert_eq!(lobby.missing_ja_players(), vec!["GuestNoJa".to_string()]);

    let lobby_bytes = Message::Lobby {
        slot: 1,
        lobby: Box::new(lobby.clone()),
    }
    .to_bytes();
    match Message::decode(&lobby_bytes).expect("decode lobby") {
        Message::Lobby {
            slot,
            lobby: decoded,
        } => {
            assert_eq!(slot, 1);
            assert!(!decoded.ja_assets);
            assert!(decoded.slots[0].as_ref().unwrap().has_ja);
            assert!(!decoded.slots[1].as_ref().unwrap().has_ja);
            assert_eq!(decoded.missing_ja_players(), vec!["GuestNoJa".to_string()]);
        }
        other => panic!("expected Lobby, got {other:?}"),
    }
}
