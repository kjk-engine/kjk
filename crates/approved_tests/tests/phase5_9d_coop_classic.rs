//! Phase D of the Classic KOTOR combat mode rework: co-op ownership,
//! removal of the ready vote and `game.coop_unpause`, per-character Enemy
//! Sighted during private conversations, per-player Classic rounds during
//! co-op Pazaak, seat checks outside the mod, leader-change walk-goal
//! preservation, and Classic view module retention when client mods are off.
//!
//! Covers every case of design doc section 6.4 and owner decision 10.1.

mod classic_mock;

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use script_ncs::catalog::Catalog;
use script_ncs::vm::ObjectId;
use sim::action::{Action, Workbench};
use sim::combat::fighter::Life;
use sim::combat::sheet::Sheet;
use sim::ground_nav::{FacingGoalEntry, NavGoalEntry};
use sim::hooks::{
    ActionCtx, CombatStepCtx, CombatantEntry, CompRowRef, CompWrite, EffectCmds, HookKey, Hooks,
    ModAction, ModHooks, ModeCaps, SimCmdRequestPause, SimModeSpec, SimV7Host, ValidatedSimCmd,
    actor_flags, pause_flags, sim_cmd,
};
use sim::module::{ObjectData, Placement};
use sim::pazaak::{Card, Match as PazaakMatch, Phase as PazaakPhase, Side as PazaakSide};
use sim::script::actions::Goal;
use sim::script::dialogue::Conversation;
use sim::script::party::{Npc, Selection};
use sim::script::{Library, Talents};
use sim::{
    Command, Kind, Level, ModPause, PendingModeSwitch, Seat, SimId, SimWorld, Snapshot, StepReason,
    TickInput, WorldConfig, step,
};

const DT_MS: u32 = 16;
const MOD_CLASSIC: u16 = 0;

fn step_at(world: &mut SimWorld, tick: u64, input: &TickInput) -> Snapshot {
    step(world, tick, input, DT_MS, StepReason::Authority)
}

fn acts(list: &[(Seat, Action)]) -> TickInput {
    let mut input = TickInput::default();
    for (seat, action) in list {
        input.act(*seat, action.clone());
    }
    input
}

fn seat_input(seats: &[Seat], list: &[(Seat, Action)]) -> TickInput {
    let mut input = TickInput::default();
    for &seat in seats {
        input.insert(seat, Command::default());
    }
    for (seat, action) in list {
        input.act(*seat, action.clone());
    }
    input
}

fn seat_body_in(snap: &Snapshot, seat: Seat) -> Option<SimId> {
    snap.entities
        .iter()
        .find(|e| {
            matches!(e.kind, Kind::Avatar(s) if s == seat)
                || e.fighter.and_then(|f| f.mind.driver) == Some(seat)
        })
        .map(|e| e.id)
}

fn dummy_conversation(
    id: u32,
    owner: SimId,
    pc: SimId,
    listener: SimId,
    joined: Vec<SimId>,
    party: bool,
) -> Conversation {
    Conversation {
        id,
        dialog: "test_dlg".into(),
        owner: ObjectId(owner.0),
        pc: ObjectId(pc.0),
        asker: ObjectId(listener.0),
        entry: 0,
        speaker: ObjectId(owner.0),
        replies: Vec::new(),
        shown_ms: 0,
        until_ms: 100_000,
        auto: false,
        paused: false,
        marks: BTreeMap::new(),
        camera: 0,
        listener: ObjectId(listener.0),
        joined: joined.into_iter().map(|s| ObjectId(s.0)).collect(),
        party,
        locked: false,
        asking: ObjectId::INVALID,
        waits_for: ObjectId::INVALID,
        dealt: ObjectId::INVALID,
        angle: 0,
        cursor: -1,
        step: 0,
        forward: true,
        defaults_seen: false,
        angles: Vec::new(),
        voice_cursor: -1,
        voices: Vec::new(),
        listener_now: ObjectId(listener.0),
        pair: (ObjectId(owner.0), ObjectId(listener.0)),
        lock_turn: Vec::new(),
        lock_head: Vec::new(),
        clip_from_ms: 0,
        chosen: None,
    }
}

fn dummy_pazaak(player: SimId) -> PazaakMatch {
    PazaakMatch {
        phase: PazaakPhase::Play,
        opponent_deck: [Card::of(1).expect("card"); 10],
        available: Vec::new(),
        most: 0,
        wager: 0,
        tutorial: false,
        end_script: String::new(),
        caller: player.0,
        player: player.0,
        sides: [PazaakSide::default(), PazaakSide::default()],
        main: Vec::new(),
        turn: 0,
        began: 0,
        due_ms: 0,
        paused: None,
        away: None,
        watchers: Vec::new(),
        hurt: false,
    }
}

/// Builds a scripted proving-ground level with party companions (`comp_0`,
/// `comp_1`, ...) and optional hostile enemies (`foe_0`, ...).
fn coop_party_level(
    companions: &[(u8, [f32; 3])],
    enemies: &[[f32; 3]],
    mods: Option<Arc<dyn ModHooks>>,
) -> Level {
    let proving = sim::determinism::proving_ground();
    let mut data = (**proving.module().expect("proving ground module")).clone();
    for &(npc, pos) in companions {
        let mut ally = ObjectData::unknown(&format!("comp_{npc}"), pos, 0.0);
        ally.sheet = Some(Sheet::commoner());
        data.placements.push(Placement::Own(ally));
    }
    for (idx, &pos) in enemies.iter().enumerate() {
        let mut foe = ObjectData::unknown(&format!("foe_{idx}"), pos, 180.0);
        let mut sheet = Sheet::commoner();
        sheet.faction = 1; // Hostile to party (faction 0).
        sheet.max_hp = 50;
        foe.sheet = Some(sheet);
        data.placements.push(Placement::Own(foe));
    }
    let library = Library::new(Catalog::default(), BTreeMap::new(), Talents::default());
    let mut level = proving.with_module(data).with_scripts(library);
    if let Some(m) = mods {
        level = level.with_mods(Some(m));
    }
    level
}

/// Attaches the placed companions (`comp_0`, `comp_1`, ...) to the party table
/// and returns `(host_pc, companion_ids, enemy_ids)`.
fn attach_party(
    world: &mut SimWorld,
    companion_npcs: &[u8],
) -> (SimId, Vec<(u8, SimId)>, Vec<SimId>) {
    let snap = world.snapshot();
    let host_pc = seat_body_in(&snap, Seat(0)).expect("host pc");
    let mut comps = Vec::new();
    let mut foes = Vec::new();
    for entity in &snap.entities {
        if matches!(entity.kind, Kind::Avatar(_)) || entity.fighter.is_none() {
            continue;
        }
        let Kind::Object(_, index) = entity.kind else {
            continue;
        };
        let Some(tag) = world
            .level()
            .module()
            .and_then(|m| m.placements.get(index as usize))
            .map(|p| match p {
                Placement::Own(d) => d.template.as_str(),
                _ => "",
            })
        else {
            continue;
        };
        if let Some(rest) = tag.strip_prefix("comp_")
            && let Ok(npc) = rest.parse::<u8>()
        {
            comps.push((npc, entity.id));
        } else if tag.starts_with("foe_") {
            foes.push(entity.id);
        }
    }
    comps.sort_by_key(|&(npc, _)| npc);
    let mut state = world.script_state().clone();
    for &npc in companion_npcs {
        let (_, id) = comps
            .iter()
            .copied()
            .find(|&(n, _)| n == npc)
            .expect("placed companion");
        state.party.available.insert(
            npc,
            Npc {
                template: format!("comp_{npc}"),
                object: Some(id.0),
                kept: None,
                template_data: None,
            },
        );
        if !state.party.members.contains(&npc) {
            state.party.members.push(npc);
        }
    }
    // Give each companion Mind::leader so `world::in_party` and `drivers::assign`
    // recognize them as party members. Restore first, then apply script state so
    // `restore_from`'s resource reset does not wipe `state.party`.
    let mut patched = world.snapshot();
    for &(_, id) in &comps {
        if let Some(ent) = patched.entities.iter_mut().find(|e| e.id == id)
            && let Some(f) = ent.fighter.as_mut()
        {
            f.mind.leader = Some(Seat(0));
            f.faction = Some(0);
        }
    }
    let level = world.level().clone();
    world.restore_from(&patched, &level).expect("restore");
    world.set_script_state(state);
    (host_pc, comps, foes)
}

// ============================================================================
// 1. Command ownership (`may_command`), `ActionCtx` caller seat/paused bit,
//    and single-body `driver_seat` across lent characters
// ============================================================================

#[test]
fn may_command_action_ctx_and_single_body_driver_seat() {
    #[derive(Default)]
    struct ProbeLog {
        action_ctx: Vec<(Option<u8>, bool, u32)>,
        may_cmd: Vec<(u8, u32, bool)>,
        driver_seats: BTreeMap<u32, u8>,
    }

    struct OwnershipHook {
        log: Arc<Mutex<ProbeLog>>,
    }

    impl ModAction for OwnershipHook {
        fn on_action(&self, _ctx: &ActionCtx, _payload: &[u8], _out: &mut EffectCmds) {}

        fn on_action_v7(
            &self,
            ctx: &ActionCtx,
            payload: &[u8],
            _comp_rows: &[CompRowRef<'_>],
            _out: &mut EffectCmds,
            _comp_writes: &mut Vec<CompWrite>,
            host: &mut dyn SimV7Host,
        ) {
            let mut log = self.log.lock().unwrap();
            log.action_ctx
                .push((ctx.caller_seat(), ctx.is_paused(), ctx.actor));
            for &chunk in payload.as_chunks::<4>().0 {
                let target_id = u32::from_le_bytes(chunk);
                let ok = host.may_command(target_id);
                log.may_cmd
                    .push((ctx.caller_seat().unwrap_or(u8::MAX), target_id, ok));
            }
            // Record driver_seat for every combatant seen by read_actor_summary.
            let mut entries = Vec::new();
            host.list_active_combatants(&mut entries);
            log.driver_seats.clear();
            for e in entries {
                if let Some(s) = host.read_actor_summary(e.entity_id) {
                    log.driver_seats.insert(e.entity_id, s.driver_seat);
                }
            }
        }
    }

    struct OwnershipMod {
        log: Arc<Mutex<ProbeLog>>,
    }

    impl ModHooks for OwnershipMod {
        fn hooks(&self) -> Hooks {
            let mut hooks = Hooks::default();
            hooks.pause_actions.insert((0, 1));
            hooks
                .action
                .insert(
                    HookKey {
                        priority: 0,
                        mod_index: 0,
                        entry: 0,
                    },
                    Box::new(OwnershipHook {
                        log: Arc::clone(&self.log),
                    }),
                )
                .unwrap();
            hooks
        }
        fn digest(&self) -> [u8; 32] {
            [0xD1; 32]
        }
    }

    let log = Arc::new(Mutex::new(ProbeLog::default()));
    let level = coop_party_level(
        &[(0, [2.0, 0.0, 0.0]), (1, [4.0, 0.0, 0.0])],
        &[[10.0, 0.0, 0.0]],
        Some(Arc::new(OwnershipMod {
            log: Arc::clone(&log),
        })),
    );
    // 2 seats: Seat 0 (Host) owns PC; Seat 1 (Guest) drives comp_0; comp_1 is
    // uncontrolled party companion; foe_0 is hostile.
    let mut world = SimWorld::new(
        WorldConfig {
            seats: 2,
            ..WorldConfig::one_seat()
        },
        level,
    )
    .expect("two-seat party world");
    let (host_pc, comps, foes) = attach_party(&mut world, &[0, 1]);
    let comp0 = comps[0].1;
    let comp1 = comps[1].1;
    let foe = foes[0];

    let mut tick = world.snapshot().tick + 1;
    let s1 = step_at(&mut world, tick, &seat_input(&[Seat(0), Seat(1)], &[]));
    let guest_body = seat_body_in(&s1, Seat(1)).expect("seat 1 drives a body");
    let free_comp = if guest_body == comp0 { comp1 } else { comp0 };

    let mut payload = Vec::new();
    for id in [host_pc.0, guest_body.0, free_comp.0, foe.0] {
        payload.extend_from_slice(&id.to_le_bytes());
    }

    // Running step: Seat 0 (Host) and Seat 1 (Guest) both query `may_command`.
    tick += 1;
    step_at(
        &mut world,
        tick,
        &seat_input(
            &[Seat(0), Seat(1)],
            &[
                (
                    Seat(0),
                    Action::Mod {
                        mod_index: 0,
                        tag: 1,
                        payload: payload.clone(),
                    },
                ),
                (
                    Seat(1),
                    Action::Mod {
                        mod_index: 0,
                        tag: 1,
                        payload: payload.clone(),
                    },
                ),
            ],
        ),
    );
    {
        let l = log.lock().unwrap();
        assert_eq!(
            l.action_ctx,
            vec![(Some(0), false, host_pc.0), (Some(1), false, guest_body.0)]
        );
        // Host may command own PC and uncontrolled companion, NOT guest's body or foe.
        assert_eq!(
            l.may_cmd,
            vec![
                (0, host_pc.0, true),
                (0, guest_body.0, false),
                (0, free_comp.0, true),
                (0, foe.0, false),
                // Guest may command ONLY its own body, NOT host's PC, free companion, or foe.
                (1, host_pc.0, false),
                (1, guest_body.0, true),
                (1, free_comp.0, false),
                (1, foe.0, false),
            ]
        );
        // Exactly one body per seat in driver_seat.
        assert_eq!(l.driver_seats.get(&host_pc.0), Some(&0));
        assert_eq!(l.driver_seats.get(&guest_body.0), Some(&1));
        assert_eq!(l.driver_seats.get(&free_comp.0), Some(&u8::MAX));
        assert_eq!(l.driver_seats.get(&foe.0), Some(&u8::MAX));
    }

    // Pause and check `ActionCtx::is_paused() == true` on zero-dt paused action.
    tick += 1;
    step_at(
        &mut world,
        tick,
        &seat_input(&[Seat(0), Seat(1)], &[(Seat(0), Action::Break)]),
    );
    log.lock().unwrap().action_ctx.clear();
    log.lock().unwrap().may_cmd.clear();
    tick += 1;
    step_at(
        &mut world,
        tick,
        &seat_input(
            &[Seat(0), Seat(1)],
            &[(
                Seat(1),
                Action::Mod {
                    mod_index: 0,
                    tag: 1,
                    payload: guest_body.0.to_le_bytes().to_vec(),
                },
            )],
        ),
    );
    assert_eq!(
        log.lock().unwrap().action_ctx,
        vec![(Some(1), true, guest_body.0)]
    );

    // Resume, then Host leads `free_comp` (lent character).
    tick += 1;
    step_at(
        &mut world,
        tick,
        &seat_input(
            &[Seat(0), Seat(1)],
            &[
                (Seat(0), Action::Resume),
                (Seat(0), Action::Lead(free_comp)),
            ],
        ),
    );
    log.lock().unwrap().action_ctx.clear();
    log.lock().unwrap().may_cmd.clear();
    tick += 1;
    step_at(
        &mut world,
        tick,
        &seat_input(
            &[Seat(0), Seat(1)],
            &[
                (
                    Seat(0),
                    Action::Mod {
                        mod_index: 0,
                        tag: 1,
                        payload: payload.clone(),
                    },
                ),
                (
                    Seat(1),
                    Action::Mod {
                        mod_index: 0,
                        tag: 1,
                        payload: payload.clone(),
                    },
                ),
            ],
        ),
    );
    {
        let l = log.lock().unwrap();
        // While Host leads `free_comp`, Host's acting body is `free_comp`!
        assert_eq!(l.action_ctx[0], (Some(0), false, free_comp.0));
        // Exactly ONE body answers to seat 0 (`free_comp`), NOT `host_pc`!
        assert_eq!(l.driver_seats.get(&free_comp.0), Some(&0));
        assert_eq!(l.driver_seats.get(&host_pc.0), Some(&u8::MAX));
        assert_eq!(l.driver_seats.get(&guest_body.0), Some(&1));
        let seat0_count = l.driver_seats.values().filter(|&&s| s == 0).count();
        let seat1_count = l.driver_seats.values().filter(|&&s| s == 1).count();
        assert_eq!(seat0_count, 1, "exactly one body answers to seat 0");
        assert_eq!(seat1_count, 1, "exactly one body answers to seat 1");
        // Host can command lent `free_comp` AND now-uncontrolled `host_pc`; Guest cannot.
        assert!(l.may_cmd.contains(&(0, free_comp.0, true)));
        assert!(l.may_cmd.contains(&(0, host_pc.0, true)));
        assert!(l.may_cmd.contains(&(1, free_comp.0, false)));
    }

    // Lent character goes back to Host's own PC -> exactly one body answers to each seat.
    tick += 1;
    step_at(
        &mut world,
        tick,
        &seat_input(&[Seat(0), Seat(1)], &[(Seat(0), Action::Lead(host_pc))]),
    );
    log.lock().unwrap().driver_seats.clear();
    tick += 1;
    step_at(
        &mut world,
        tick,
        &seat_input(
            &[Seat(0), Seat(1)],
            &[(
                Seat(0),
                Action::Mod {
                    mod_index: 0,
                    tag: 1,
                    payload: Vec::new(),
                },
            )],
        ),
    );
    {
        let l = log.lock().unwrap();
        assert_eq!(l.driver_seats.get(&host_pc.0), Some(&0));
        assert_eq!(l.driver_seats.get(&free_comp.0), Some(&u8::MAX));
        assert_eq!(l.driver_seats.get(&guest_body.0), Some(&1));
        assert_eq!(l.driver_seats.values().filter(|&&s| s == 0).count(), 1);
        assert_eq!(l.driver_seats.values().filter(|&&s| s == 1).count(), 1);
    }
}

// ============================================================================
// 2. Real Classic WASM mod: guest naming another player's character queues
//    nothing; host commands uncontrolled companion; guest F7 ignored;
//    mode off during pause keeps pause
// ============================================================================

#[test]
fn classic_wasm_guest_cannot_command_other_player_and_host_commands_free_companion() {
    use record::{ModManifest, SolvedMod};
    use session::mod_hooks;

    let root = approved_tests::workspace().join("mods/kotor-classic-rtwp");
    let solved = vec![SolvedMod {
        manifest: ModManifest::from_file(&root.join("mod.toml")).expect("manifest"),
        root: root.clone(),
        profile_index: None,
    }];
    let indices = record::sim_mod_indices(&solved);
    let inputs = mod_hooks::resolve_inputs_with_indices(&solved, &indices).expect("inputs");
    let components =
        mod_hooks::resolve_components_with_indices(&solved, &indices).expect("components");
    let modules = mod_hooks::wasm_mods_with_indices(&solved, &indices).expect("mods");
    let kv = mod_hooks::resolve_kv_specs(&solved, &indices).expect("kv");
    let mut book = rules::RuleBook::defaults();
    book.apply_mod_toml(
        &std::fs::read_to_string(root.join("rules/rtwp.toml")).expect("rules"),
        "kjk.kotor.classic_rtwp",
    )
    .expect("rules");
    let hooks: Arc<dyn ModHooks> = Arc::new(
        mod_hooks::hooks_of_full(
            &book,
            &modules,
            &|_, _| None,
            [0xD2; 32],
            &inputs,
            &components,
        )
        .expect("mount wasm")
        .with_state_metadata(kv, Vec::new())
        .with_mod_settings(mod_hooks::resolve_settings_with_indices(&solved, &indices)),
    );

    let classic_modes = {
        let mut b = sim::CombatModeRegistry::builder();
        let _ = b.register_builtin_with_rules(combat_rtwp::MOD_INDEX, |book| {
            Box::new(combat_rtwp::ClassicMode::from_rule_book(book))
        });
        b.build()
    };
    let level = coop_party_level(
        &[(0, [2.0, 0.0, 0.0]), (1, [4.0, 0.0, 0.0])],
        &[[10.0, 0.0, 0.0]],
        Some(hooks),
    )
    .with_combat_modes(classic_modes);
    let mut world = SimWorld::new_with_rules(
        WorldConfig {
            seats: 2,
            ..WorldConfig::one_seat()
        },
        level,
        Arc::new(book),
    )
    .expect("world");
    let (host_pc, comps, foes) = attach_party(&mut world, &[0, 1]);
    let foe = foes[0];

    // Guest F7 changes nothing.
    let mut tick = world.snapshot().tick + 1;
    let s1 = step_at(
        &mut world,
        tick,
        &seat_input(
            &[Seat(0), Seat(1)],
            &[(
                Seat(1),
                Action::SetModMode {
                    mod_index: combat_rtwp::MOD_INDEX,
                    active: true,
                },
            )],
        ),
    );
    assert!(
        s1.active_sim_modes.is_empty(),
        "guest F7 must not turn Classic mode on"
    );

    // Host turns Classic mode on.
    tick += 1;
    let s2 = step_at(
        &mut world,
        tick,
        &seat_input(
            &[Seat(0), Seat(1)],
            &[(
                Seat(0),
                Action::SetModMode {
                    mod_index: combat_rtwp::MOD_INDEX,
                    active: true,
                },
            )],
        ),
    );
    assert!(s2.active_sim_modes.contains(&combat_rtwp::MOD_INDEX));
    let guest_body = seat_body_in(&s2, Seat(1)).expect("guest body");
    let free_comp = if guest_body == comps[0].1 {
        comps[1].1
    } else {
        comps[0].1
    };

    // Pause so actions queue without running rounds.
    tick += 1;
    step_at(
        &mut world,
        tick,
        &seat_input(&[Seat(0), Seat(1)], &[(Seat(0), Action::Break)]),
    );

    // `set_target` (tag 5) payload naming another actor: [target_id: u32, actor_id: u32].
    let set_target_for = |target: u32, actor: u32| -> Action {
        let mut p = Vec::with_capacity(8);
        p.extend_from_slice(&target.to_le_bytes());
        p.extend_from_slice(&actor.to_le_bytes());
        Action::Mod {
            mod_index: combat_rtwp::MOD_INDEX,
            tag: 5,
            payload: p,
        }
    };

    // 1. Guest tries to set target on Host's PC -> dropped (`may_command` false)!
    tick += 1;
    let after_guest = step_at(
        &mut world,
        tick,
        &seat_input(
            &[Seat(0), Seat(1)],
            &[(Seat(1), set_target_for(foe.0, host_pc.0))],
        ),
    );
    let host_target = after_guest
        .entities
        .iter()
        .find(|e| e.id == host_pc)
        .and_then(|e| e.fighter)
        .and_then(|f| f.target);
    assert_eq!(
        host_target, None,
        "guest input naming Host's PC must queue nothing"
    );

    // 2. Host sets target on uncontrolled companion `free_comp` -> succeeds!
    tick += 1;
    let after_host = step_at(
        &mut world,
        tick,
        &seat_input(
            &[Seat(0), Seat(1)],
            &[(Seat(0), set_target_for(foe.0, free_comp.0))],
        ),
    );
    let free_target = after_host
        .entities
        .iter()
        .find(|e| e.id == free_comp)
        .and_then(|e| e.fighter)
        .and_then(|f| f.target);
    assert_eq!(
        free_target,
        Some(foe),
        "host must be able to command an uncontrolled party companion"
    );

    // 3. Guest F7 while Classic mode is on does NOT turn it off.
    tick += 1;
    let still_on = step_at(
        &mut world,
        tick,
        &seat_input(
            &[Seat(0), Seat(1)],
            &[(
                Seat(1),
                Action::SetModMode {
                    mod_index: combat_rtwp::MOD_INDEX,
                    active: false,
                },
            )],
        ),
    );
    assert!(
        still_on.active_sim_modes.contains(&combat_rtwp::MOD_INDEX),
        "guest F7 must not turn Classic mode off"
    );

    // 4. Host turns Classic mode off while paused -> game stays paused!
    tick += 1;
    let off_paused = step_at(
        &mut world,
        tick,
        &seat_input(
            &[Seat(0), Seat(1)],
            &[(
                Seat(0),
                Action::SetModMode {
                    mod_index: combat_rtwp::MOD_INDEX,
                    active: false,
                },
            )],
        ),
    );
    assert!(off_paused.active_sim_modes.is_empty());
    assert!(
        off_paused.paused_by.is_some(),
        "turning Classic mode off during a pause must keep the game paused"
    );
}

// ============================================================================
// 3. Mod cannot resume (`REQUEST_PAUSE` refuses RESUME & FORCE)
// ============================================================================

#[test]
fn mod_request_pause_refuses_resume_and_force() {
    let results: Arc<Mutex<Vec<Result<(), i32>>>> = Arc::new(Mutex::new(Vec::new()));

    struct BadResumeMod {
        results: Arc<Mutex<Vec<Result<(), i32>>>>,
    }

    impl ModHooks for BadResumeMod {
        fn hooks(&self) -> Hooks {
            let mut hooks = Hooks::default();
            hooks.pause_actions.insert((0, 1));
            let res = Arc::clone(&self.results);
            hooks
                .action
                .insert(
                    HookKey {
                        priority: 0,
                        mod_index: 0,
                        entry: 0,
                    },
                    Box::new(BadResumeAction(res)),
                )
                .unwrap();
            hooks
        }
        fn digest(&self) -> [u8; 32] {
            [0xD3; 32]
        }
    }

    struct BadResumeAction(Arc<Mutex<Vec<Result<(), i32>>>>);
    impl ModAction for BadResumeAction {
        fn on_action(&self, _: &ActionCtx, _: &[u8], _: &mut EffectCmds) {}
        fn on_action_v7(
            &self,
            _: &ActionCtx,
            _: &[u8],
            _: &[CompRowRef<'_>],
            _: &mut EffectCmds,
            _: &mut Vec<CompWrite>,
            host: &mut dyn SimV7Host,
        ) {
            let mut out = self.0.lock().unwrap();
            for flags in [
                pause_flags::RESUME,
                pause_flags::FORCE,
                pause_flags::RESUME | pause_flags::FORCE,
            ] {
                out.push(host.emit_sim_cmd(
                    0,
                    ValidatedSimCmd::RequestPause(SimCmdRequestPause {
                        kind: sim_cmd::REQUEST_PAUSE,
                        flags,
                        reason_tag: 0,
                        caller_seat: 0,
                        pad: 0,
                    }),
                ));
            }
        }
    }

    let level = Level::arena().with_mods(Some(Arc::new(BadResumeMod {
        results: Arc::clone(&results),
    })));
    let mut world = SimWorld::new(WorldConfig::one_seat(), level).expect("world");
    step_at(&mut world, 1, &acts(&[(Seat(0), Action::Break)]));
    let snap = step_at(
        &mut world,
        2,
        &acts(&[(
            Seat(0),
            Action::Mod {
                mod_index: 0,
                tag: 1,
                payload: Vec::new(),
            },
        )]),
    );
    assert!(
        snap.paused_by.is_some(),
        "mod RESUME/FORCE must not end pause"
    );
    assert_eq!(
        *results.lock().unwrap(),
        vec![
            Err(mod_abi::wasm::SIM_ERR_INVALID_CMD),
            Err(mod_abi::wasm::SIM_ERR_INVALID_CMD),
            Err(mod_abi::wasm::SIM_ERR_INVALID_CMD),
        ]
    );
}

// ============================================================================
// 4. Enemy Sighted during a guest's private conversation (case 22)
// ============================================================================

#[test]
fn enemy_sighted_in_conversation_flag_and_private_talk_co_op() {
    #[derive(Default)]
    struct TalkSnapshot {
        in_conv: BTreeMap<u32, bool>,
        ctx_conversations: Vec<u32>,
    }

    struct TalkProbeMod {
        out: Arc<Mutex<TalkSnapshot>>,
    }

    impl ModHooks for TalkProbeMod {
        fn hooks(&self) -> Hooks {
            let mut hooks = Hooks::default();
            hooks.sim_modes.push(SimModeSpec {
                mod_index: 0,
                caps: ModeCaps::COMBAT_ACTION,
                ground_nav: false,
                switchable: false,
            });
            let out = Arc::clone(&self.out);
            hooks
                .combat_tick
                .insert(
                    HookKey {
                        priority: 0,
                        mod_index: 0,
                        entry: 0,
                    },
                    Box::new(move |ctx: &CombatStepCtx, host: &mut dyn SimV7Host| {
                        let mut guard = out.lock().unwrap();
                        guard.ctx_conversations.push(ctx.conversations);
                        let mut list = Vec::new();
                        host.list_active_combatants(&mut list);
                        guard.in_conv.clear();
                        for c in list {
                            if let Some(s) = host.read_actor_summary(c.entity_id) {
                                guard.in_conv.insert(
                                    c.entity_id,
                                    s.actor_flags & actor_flags::IN_CONVERSATION != 0,
                                );
                            }
                        }
                    }),
                )
                .unwrap();
            hooks
        }
        fn digest(&self) -> [u8; 32] {
            [0xD4; 32]
        }
    }

    let out = Arc::new(Mutex::new(TalkSnapshot::default()));
    let level = coop_party_level(
        &[(0, [2.0, 0.0, 0.0]), (1, [4.0, 0.0, 0.0])],
        &[[10.0, 0.0, 0.0]],
        Some(Arc::new(TalkProbeMod {
            out: Arc::clone(&out),
        })),
    );
    let mut world = SimWorld::new(
        WorldConfig {
            seats: 3,
            ..WorldConfig::one_seat()
        },
        level,
    )
    .expect("3-seat world");
    let (host_pc, comps, foes) = attach_party(&mut world, &[0, 1]);
    let npc_owner = foes[0];

    let seats = [Seat(0), Seat(1), Seat(2)];
    let mut tick = world.snapshot().tick + 1;
    let s1 = step_at(&mut world, tick, &seat_input(&seats, &[]));
    let guest1 = seat_body_in(&s1, Seat(1)).expect("guest 1 body");
    let guest2 = seat_body_in(&s1, Seat(2)).expect("guest 2 body");
    assert_eq!(comps.len(), 2);

    // Baseline: nobody talking, `world_conversations == 0`.
    assert_eq!(out.lock().unwrap().ctx_conversations, vec![0]);

    // Guest 1 starts a PRIVATE conversation (`party: false`), Guest 2 joins it.
    // Even though `c.pc == host_pc` (as KOTOR scripts always set GetFirstPC()),
    // Host is NOT in this conversation (`c.listener == guest1`).
    let mut st = world.script_state().clone();
    st.talk.next = 1;
    st.talk.conversations.push(dummy_conversation(
        0,
        npc_owner,
        host_pc,
        guest1,
        vec![guest2],
        false,
    ));
    world.set_script_state(st);

    tick += 1;
    step_at(&mut world, tick, &seat_input(&seats, &[]));
    {
        let guard = out.lock().unwrap();
        assert_eq!(
            guard.in_conv.get(&host_pc.0),
            Some(&false),
            "host must NOT have IN_CONVERSATION during guest's private talk"
        );
        assert_eq!(
            guard.in_conv.get(&guest1.0),
            Some(&true),
            "guest listener must have IN_CONVERSATION"
        );
        assert_eq!(
            guard.in_conv.get(&guest2.0),
            Some(&true),
            "joined guest must have IN_CONVERSATION"
        );
        assert_eq!(
            guard.in_conv.get(&npc_owner.0),
            Some(&true),
            "conversation owner must have IN_CONVERSATION"
        );
        // Private conversation must NOT bump `world_conversations`!
        assert_eq!(
            guard.ctx_conversations.last(),
            Some(&0),
            "private conversation must not bump world_conversations"
        );
    }

    // Now a world-holding conversation (`party: true`) starts ->
    // `world_conversations` bumps to 1!
    let mut st = world.script_state().clone();
    st.talk.next = 2;
    st.talk.conversations = vec![dummy_conversation(
        1,
        npc_owner,
        host_pc,
        host_pc,
        Vec::new(),
        true,
    )];
    world.set_script_state(st);
    tick += 1;
    let held_snap = step_at(&mut world, tick, &seat_input(&seats, &[]));
    assert_eq!(
        held_snap.world_conversations, 1,
        "world-holding conversation increments world_conversations"
    );
}

#[test]
fn classic_wasm_enemy_sighted_skips_only_talking_players_in_coop() {
    use classic_mock::{MockSimHost, fighter, load_sim_guest, melee_weapon};
    use mod_abi::sim_v7::{combat_ctx_flags, combatant_flags};

    let mut guest = load_sim_guest();
    const HOST: u32 = 1;
    const GUEST1: u32 = 2;
    const GUEST2: u32 = 3;
    const FOE_NEAR_GUESTS: u32 = 10;
    const FOE_NEAR_HOST: u32 = 11;

    let mut host = MockSimHost::new();
    host.settings.insert(
        "autopause_enemy_sighted".into(),
        sim_core::hooks::SimSettingValue::Bool(true),
    );

    let mut h = fighter(HOST, true, [0.0, 0.0, 0.0], melee_weapon(false));
    h.side = combatant_flags::PARTY | combatant_flags::ALIVE | combatant_flags::PLAYER_CONTROLLED;
    h.summary.driver_seat = 0;
    h.summary.combat_until_ms = 0;

    let mut g1 = fighter(GUEST1, true, [100.0, 0.0, 0.0], melee_weapon(false));
    g1.side = combatant_flags::PARTY | combatant_flags::ALIVE | combatant_flags::PLAYER_CONTROLLED;
    g1.summary.driver_seat = 1;
    g1.summary.combat_until_ms = 0;
    g1.summary.actor_flags |= actor_flags::IN_CONVERSATION;

    let mut g2 = fighter(GUEST2, true, [102.0, 0.0, 0.0], melee_weapon(false));
    g2.side = combatant_flags::PARTY | combatant_flags::ALIVE | combatant_flags::PLAYER_CONTROLLED;
    g2.summary.driver_seat = 2;
    g2.summary.combat_until_ms = 0;
    g2.summary.actor_flags |= actor_flags::IN_CONVERSATION;

    let mut foe_guests = fighter(
        FOE_NEAR_GUESTS,
        false,
        [105.0, 0.0, 0.0],
        melee_weapon(false),
    );
    foe_guests.side = combatant_flags::HOSTILE | combatant_flags::ALIVE;
    foe_guests.summary.combat_until_ms = 0;

    host.actors.insert(HOST, h);
    host.actors.insert(GUEST1, g1);
    host.actors.insert(GUEST2, g2);
    host.actors.insert(FOE_NEAR_GUESTS, foe_guests);
    host.activate_mode(&mut guest, 0, 1000);

    // Step 1: only talking guests (listener + joined) are within 30 m of
    // FOE_NEAR_GUESTS; Host is 105 m away -> NO Enemy Sighted pause!
    host.tick_with(&mut guest, 0, 1016, 0, 16);
    assert!(
        host.pauses().is_empty(),
        "talking listener and joined guest must be excluded from Enemy Sighted"
    );

    // Step 2: a hostile enters Host's view while guests remain in private talk
    // -> Host triggers Enemy Sighted pause (reason 1)!
    let mut foe_host = fighter(FOE_NEAR_HOST, false, [10.0, 0.0, 0.0], melee_weapon(false));
    foe_host.side = combatant_flags::HOSTILE | combatant_flags::ALIVE;
    foe_host.summary.combat_until_ms = 0;
    host.actors.insert(FOE_NEAR_HOST, foe_host);
    host.cmds.clear();
    host.tick_with(&mut guest, 0, 1032, 0, 16);
    assert_eq!(
        host.pauses()
            .iter()
            .map(|p| p.reason_tag)
            .collect::<Vec<_>>(),
        vec![1],
        "host must still trigger Enemy Sighted while guests talk privately"
    );

    // Step 3: while enemy_seen memory is still active, no spurious re-pause.
    host.cmds.clear();
    host.tick_with(&mut guest, 0, 1048, combat_ctx_flags::IN_COMBAT, 16);
    assert!(host.pauses().is_empty());
}

// ============================================================================
// 5. Classic rounds while a guest plays Pazaak (Owner decision 10.1)
// ============================================================================

#[test]
fn coop_pazaak_stops_only_pazaak_player_while_host_keeps_fighting() {
    struct PazaakProbeMod {
        seen: Arc<Mutex<Vec<Vec<u32>>>>,
    }

    impl ModHooks for PazaakProbeMod {
        fn hooks(&self) -> Hooks {
            let mut hooks = Hooks::default();
            hooks.sim_modes.push(SimModeSpec {
                mod_index: 0,
                caps: ModeCaps::COMBAT_ACTION,
                ground_nav: false,
                switchable: false,
            });
            let seen = Arc::clone(&self.seen);
            hooks
                .combat_tick
                .insert(
                    HookKey {
                        priority: 0,
                        mod_index: 0,
                        entry: 0,
                    },
                    Box::new(move |_ctx: &CombatStepCtx, host: &mut dyn SimV7Host| {
                        let mut list: Vec<CombatantEntry> = Vec::new();
                        host.list_active_combatants(&mut list);
                        seen.lock()
                            .unwrap()
                            .push(list.into_iter().map(|e| e.entity_id).collect());
                    }),
                )
                .unwrap();
            hooks
        }
        fn digest(&self) -> [u8; 32] {
            [0xD5; 32]
        }
    }

    let seen = Arc::new(Mutex::new(Vec::new()));
    let level = coop_party_level(
        &[(0, [2.0, 0.0, 0.0])],
        &[[8.0, 0.0, 0.0]],
        Some(Arc::new(PazaakProbeMod {
            seen: Arc::clone(&seen),
        })),
    );
    let mut world = SimWorld::new(
        WorldConfig {
            seats: 2,
            ..WorldConfig::one_seat()
        },
        level,
    )
    .expect("2-seat world");
    let (host_pc, _comps, foes) = attach_party(&mut world, &[0]);
    let foe = foes[0];
    let seats = [Seat(0), Seat(1)];

    let mut tick = world.snapshot().tick + 1;
    let s1 = step_at(&mut world, tick, &seat_input(&seats, &[]));
    let guest_body = seat_body_in(&s1, Seat(1)).expect("guest body");

    // Guest sits at a Pazaak table.
    let mut with_pazaak = s1.clone();
    with_pazaak.pazaak.push(dummy_pazaak(guest_body));
    let lvl = world.level().clone();
    world.restore_from(&with_pazaak, &lvl).expect("restore");
    seen.lock().unwrap().clear();

    tick += 1;
    step_at(&mut world, tick, &seat_input(&seats, &[]));
    let ticks = seen.lock().unwrap();
    assert_eq!(
        ticks.len(),
        1,
        "combat_tick must still run when only a guest is playing Pazaak"
    );
    assert!(
        ticks[0].contains(&host_pc.0),
        "host must keep fighting in Classic rounds while guest plays Pazaak"
    );
    assert!(
        ticks[0].contains(&foe.0),
        "hostile enemy must remain active in Classic rounds"
    );
    assert!(
        !ticks[0].contains(&guest_body.0),
        "guest at a Pazaak table must be excluded from Classic rounds"
    );
}

// ============================================================================
// 6. Seat checks outside the mod (Section 3.5)
// ============================================================================

#[test]
fn seat_checks_party_selection_shared_screens_workbench_and_cast() {
    // 6a. Guest's scripted party selection, ScreenOpened, SubScreen, and
    //     Breakdown/Create at a bench the guest did not open are refused;
    //     Host's (or bench opener's) succeed.
    let level = coop_party_level(&[(0, [2.0, 0.0, 0.0]), (1, [4.0, 0.0, 0.0])], &[], None);
    let mut world = SimWorld::new(
        WorldConfig {
            seats: 2,
            ..WorldConfig::one_seat()
        },
        level,
    )
    .expect("2-seat world");
    let (host_pc, comps, _) = attach_party(&mut world, &[0, 1]);
    let seats = [Seat(0), Seat(1)];
    let mut tick = world.snapshot().tick + 1;
    let s1 = step_at(&mut world, tick, &seat_input(&seats, &[]));
    let guest_body = seat_body_in(&s1, Seat(1)).expect("guest body");
    let free_npc = if guest_body == comps[0].1 { 1u8 } else { 0u8 };

    // Open a scripted party selection (`state.party.selection = Some(...)`).
    let mut st = world.script_state().clone();
    st.party.selection = Some(Selection {
        exit: String::new(),
        forced: Vec::new(),
        cancel: true,
    });
    world.set_script_state(st);

    // Guest tries ChooseParty -> must be ignored (selection stays open!).
    tick += 1;
    step_at(
        &mut world,
        tick,
        &seat_input(
            &seats,
            &[(Seat(1), Action::ChooseParty(Some([free_npc, 255])))],
        ),
    );
    assert!(
        world.script_state().party.selection.is_some(),
        "guest ChooseParty must be refused on a scripted party selection"
    );

    // Host sends ChooseParty -> accepted (selection closes).
    tick += 1;
    step_at(
        &mut world,
        tick,
        &seat_input(&seats, &[(Seat(0), Action::ChooseParty(None))]),
    );
    assert!(
        world.script_state().party.selection.is_none(),
        "host ChooseParty must be accepted"
    );

    // Guest sends ScreenOpened & SubScreen(4) -> ignored!
    tick += 1;
    step_at(
        &mut world,
        tick,
        &seat_input(
            &seats,
            &[
                (Seat(1), Action::ScreenOpened),
                (Seat(1), Action::SubScreen(4)),
            ],
        ),
    );
    assert_eq!(
        world.script_state().subscreen,
        0,
        "guest SubScreen must not mutate shared state.subscreen"
    );
    assert!(
        world.script_state().pending.is_empty(),
        "guest ScreenOpened/SubScreen must not queue shared screen scripts"
    );

    // Host sends SubScreen(4) -> sets shared state.subscreen!
    tick += 1;
    step_at(
        &mut world,
        tick,
        &seat_input(&seats, &[(Seat(0), Action::SubScreen(4))]),
    );
    assert_eq!(world.script_state().subscreen, 4);

    // Workbench: Host opened a bench (`maker: host_pc.0`). Guest sends
    // Breakdown and Create -> both refused (components unchanged, CannotUse)!
    let mut st = world.script_state().clone();
    st.components = 500;
    world.set_script_state(st);
    let _ = world.take_notices();
    let host_bench = Workbench {
        list: String::new(),
        lab: false,
        maker: host_pc.0,
    };
    tick += 1;
    step_at(
        &mut world,
        tick,
        &seat_input(
            &seats,
            &[
                (
                    Seat(1),
                    Action::Breakdown {
                        bench: host_bench.clone(),
                        item: 999,
                    },
                ),
                (
                    Seat(1),
                    Action::Create {
                        bench: host_bench,
                        row: 0,
                    },
                ),
            ],
        ),
    );
    let notices = world.take_notices();
    assert_eq!(world.script_state().components, 500);
    assert!(
        notices
            .iter()
            .any(|(seat, notice)| *seat == Seat(1) && *notice == sim::notice::Notice::CannotUse),
        "guest Breakdown/Create at host's bench must be refused with CannotUse: {notices:?}"
    );

    // 6b. Guest's `Action::Cast` is refused while `force.cast` is replaced.
    struct ForceReplaceMod;
    impl ModHooks for ForceReplaceMod {
        fn hooks(&self) -> Hooks {
            let mut hooks = Hooks::default();
            hooks.sim_modes.push(SimModeSpec {
                mod_index: 0,
                caps: ModeCaps::FORCE_CAST,
                ground_nav: false,
                switchable: false,
            });
            hooks
        }
        fn digest(&self) -> [u8; 32] {
            [0xD6; 32]
        }
    }
    let force_level = coop_party_level(
        &[(0, [2.0, 0.0, 0.0])],
        &[[8.0, 0.0, 0.0]],
        Some(Arc::new(ForceReplaceMod)),
    );
    let mut fworld = SimWorld::new(
        WorldConfig {
            seats: 2,
            ..WorldConfig::one_seat()
        },
        force_level,
    )
    .expect("force-replaced world");
    let (_, _, ffoes) = attach_party(&mut fworld, &[0]);
    let mut ftick = fworld.snapshot().tick + 1;
    let fs1 = step_at(&mut fworld, ftick, &seat_input(&seats, &[]));
    let fguest = seat_body_in(&fs1, Seat(1)).expect("guest body");
    ftick += 1;
    step_at(
        &mut fworld,
        ftick,
        &seat_input(
            &seats,
            &[(
                Seat(1),
                Action::Cast {
                    row: 12,
                    target: ffoes[0].0,
                },
            )],
        ),
    );
    assert!(
        fworld
            .script_state()
            .actions
            .get(&fguest.0)
            .is_none_or(|q| q.is_empty()),
        "guest Action::Cast must be refused while force.cast is replaced"
    );
}

// ============================================================================
// 7. Leader change keeps walk and facing goals (Section 3.7, case 15)
// ============================================================================

#[test]
fn leader_change_keeps_walk_and_facing_goals_running_and_paused() {
    struct GroundNavMod;
    impl ModHooks for GroundNavMod {
        fn hooks(&self) -> Hooks {
            let mut hooks = Hooks::default();
            hooks.sim_modes.push(SimModeSpec {
                mod_index: MOD_CLASSIC,
                caps: ModeCaps::COMBAT_ACTION,
                ground_nav: true,
                switchable: true,
            });
            hooks
        }
        fn digest(&self) -> [u8; 32] {
            [0xD5; 32]
        }
    }

    let level = coop_party_level(&[(0, [2.0, 0.0, 0.0])], &[], Some(Arc::new(GroundNavMod)));
    let mut world = SimWorld::new(WorldConfig::one_seat(), level).expect("world");
    let (host_pc, comps, _) = attach_party(&mut world, &[0]);
    let comp0 = comps[0].1;

    let nav = NavGoalEntry {
        goal: Goal {
            point: [200.0, 0.0, 0.0],
            range: 32.0,
            run: true,
        },
        target: None,
        face_target: false,
        owner_mod: 0,
    };
    let facing = FacingGoalEntry {
        yaw_deg: 90.0,
        owner_mod: 0,
    };

    // Activate ground_nav mode, place walk and facing goals on comp0,
    // then switch leader to comp0 while RUNNING.
    let mut tick = world.snapshot().tick + 1;
    let mut snap = step_at(
        &mut world,
        tick,
        &seat_input(
            &[Seat(0)],
            &[(
                Seat(0),
                Action::SetModMode {
                    mod_index: MOD_CLASSIC,
                    active: true,
                },
            )],
        ),
    );
    snap.mod_nav_goals = vec![(comp0, nav)];
    snap.mod_facing_goals = vec![(comp0, facing)];
    let saved_scripts = world.script_state().clone();
    let lvl = world.level().clone();
    world.restore_from(&snap, &lvl).expect("restore");
    world.set_script_state(saved_scripts);

    tick += 1;
    let running_after = step_at(
        &mut world,
        tick,
        &seat_input(&[Seat(0)], &[(Seat(0), Action::Lead(comp0))]),
    );
    assert_eq!(running_after.leading, Some(comp0));
    assert!(
        running_after
            .mod_nav_goals
            .iter()
            .any(|(id, _)| *id == comp0),
        "leader change while running must keep the new leader's walk goal"
    );
    assert!(
        running_after
            .mod_facing_goals
            .iter()
            .any(|(id, _)| *id == comp0),
        "leader change while running must keep the new leader's facing goal"
    );

    // Pause, place walk and facing goals on host_pc, switch leader back while PAUSED.
    tick += 1;
    let mut paused = step_at(
        &mut world,
        tick,
        &seat_input(&[Seat(0)], &[(Seat(0), Action::Break)]),
    );
    paused.mod_nav_goals = vec![(host_pc, nav)];
    paused.mod_facing_goals = vec![(host_pc, facing)];
    let saved_scripts = world.script_state().clone();
    world.restore_from(&paused, &lvl).expect("restore");
    world.set_script_state(saved_scripts);

    tick += 1;
    let paused_after = step_at(
        &mut world,
        tick,
        &seat_input(&[Seat(0)], &[(Seat(0), Action::Lead(host_pc))]),
    );
    assert_eq!(paused_after.leading, None);
    assert!(
        paused_after
            .mod_nav_goals
            .iter()
            .any(|(id, _)| *id == host_pc),
        "leader change while paused must keep the new leader's walk goal"
    );
    assert!(
        paused_after
            .mod_facing_goals
            .iter()
            .any(|(id, _)| *id == host_pc),
        "leader change while paused must keep the new leader's facing goal"
    );
}

// ============================================================================
// 8. Late joiner receives mode, counter, pending switch, pending finishers,
//    and pause reason; area change clears `mod_pause`
// ============================================================================

#[test]
fn late_joiner_snapshot_preserves_mode_finisher_and_pause_reason() {
    struct SwitchMod;
    impl ModHooks for SwitchMod {
        fn hooks(&self) -> Hooks {
            let mut hooks = Hooks::default();
            hooks.sim_modes.push(SimModeSpec {
                mod_index: MOD_CLASSIC,
                caps: ModeCaps::COMBAT_ACTION,
                ground_nav: true,
                switchable: true,
            });
            hooks
        }
        fn digest(&self) -> [u8; 32] {
            [0xD8; 32]
        }
    }

    let level = sim::determinism::proving_ground().with_mods(Some(Arc::new(SwitchMod)));
    let mut host = SimWorld::new(
        WorldConfig {
            seats: 2,
            ..WorldConfig::one_seat()
        },
        level.clone(),
    )
    .expect("host");
    let next_tick = host.snapshot().tick + 1;
    let mut snap = step_at(&mut host, next_tick, &TickInput::default());
    snap.active_sim_modes = vec![MOD_CLASSIC];
    snap.mode_epoch = 7;
    snap.pending_mode_switch = Some(PendingModeSwitch {
        mod_index: MOD_CLASSIC,
        active: false,
    });
    snap.paused_by = Some(Seat(0));
    snap.mod_pause = Some(ModPause {
        owner_mod: u32::from(MOD_CLASSIC),
        reason_tag: 4,
    });
    snap.world_conversations = 5;
    let first_id = snap.entities[0].id;
    snap.entities[0].fighter.as_mut().unwrap().finisher = Some(first_id);

    // Encode over the wire -> decode -> restore on late joiner.
    let wire = snap.encode();
    let decoded = Snapshot::decode(&wire).expect("decode late-join snapshot");
    assert_eq!(decoded.active_sim_modes, vec![MOD_CLASSIC]);
    assert_eq!(decoded.mode_epoch, 7);
    assert_eq!(decoded.pending_mode_switch, snap.pending_mode_switch);
    assert_eq!(decoded.mod_pause, snap.mod_pause);
    assert_eq!(decoded.world_conversations, 5);
    assert_eq!(
        decoded.entities[0].fighter.unwrap().finisher,
        Some(first_id)
    );

    let mut joiner = SimWorld::from_snapshot(&decoded, level.clone()).expect("late joiner restore");
    assert_eq!(joiner.mod_pause_reason(), Some(4));
    let re_snap = joiner.snapshot();
    assert_eq!(re_snap.active_sim_modes, vec![MOD_CLASSIC]);
    assert_eq!(re_snap.mode_epoch, 7);
    assert_eq!(re_snap.pending_mode_switch, snap.pending_mode_switch);
    assert_eq!(re_snap.mod_pause, snap.mod_pause);
    assert_eq!(re_snap.world_conversations, 5);
    assert_eq!(
        re_snap.entities[0].fighter.unwrap().finisher,
        Some(first_id)
    );
    assert_eq!(re_snap.entities[0].fighter.unwrap().life, Life::Alive);

    // Area change (`SimWorld::install`) clears `mod_pause` and `paused_by`.
    let installed = joiner.install(level, None).expect("area install");
    assert_eq!(installed.paused_by, None);
    assert_eq!(installed.mod_pause, None);
    assert_eq!(joiner.mod_pause_reason(), None);
    assert_eq!(installed.world_conversations, 5);
}

// ============================================================================
// 9. Client policy (Section 3.6): A [sim] mod's [view_wasm] stays mounted when
//    client mods are off, while a view-only mod is unmounted
// ============================================================================

#[cfg(all(feature = "rig", feature = "wasm"))]
#[test]
fn client_mods_off_keeps_sim_view_mod_and_unmounts_view_only_mod() {
    use vfs::Game;
    use vfs::profile::{LayerKind, Profile, ProfileLayer};

    let Some(view_wasm_bytes) = approved_tests::sith_bleed_hud_module(env!("CARGO_TARGET_TMPDIR"))
    else {
        return;
    };

    let tmp =
        std::env::temp_dir().join(format!("kjk-phase5-9d-view-policy-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    let sim_view_dir = tmp.join("sim-with-view");
    let view_only_dir = tmp.join("view-only-hud");
    std::fs::create_dir_all(&sim_view_dir).unwrap();
    std::fs::create_dir_all(&view_only_dir).unwrap();
    std::fs::write(sim_view_dir.join("sim_view.wasm"), &view_wasm_bytes).unwrap();
    std::fs::write(view_only_dir.join("hud_only.wasm"), &view_wasm_bytes).unwrap();

    std::fs::write(
        sim_view_dir.join("mod.toml"),
        r#"
[mod]
id = "test.sim_with_view_hud"
name = "Sim Mode With View HUD"
version = "0.1.0"
game = "tsl"
tier = 3
engine_api = "0.3"

[capabilities]
sim_replace = true
view_wasm = true

[sim]
replaces = ["combat.action"]
switchable = true

[view_wasm]
module = "sim_view.wasm"
priority = 0
"#,
    )
    .unwrap();
    std::fs::write(
        view_only_dir.join("mod.toml"),
        r#"
[mod]
id = "test.view_only_hud"
name = "View Only HUD"
version = "0.1.0"
game = "tsl"
tier = 1
engine_api = "0.3"

[capabilities]
view_wasm = true

[view_wasm]
module = "hud_only.wasm"
priority = 50
"#,
    )
    .unwrap();

    let profile = Profile {
        schema_version: 1,
        name: "coop-policy-test".into(),
        game: Game::Kotor2,
        layers: vec![
            ProfileLayer {
                name: "sim-view".into(),
                kind: LayerKind::ModFolder,
                enabled: true,
                path: Some(sim_view_dir),
                namespace: None,
            },
            ProfileLayer {
                name: "view-only".into(),
                kind: LayerKind::ModFolder,
                enabled: true,
                path: Some(view_only_dir),
                namespace: None,
            },
        ],
        rules_override: None,
    };
    let loaded =
        kjk_game::profile::LoadedProfile::from_profile(profile, Some(&tmp)).expect("load profile");

    let mut runtime = kjk_game::view_mods::ViewModRuntime::default();
    runtime
        .apply_policy(Some(&loaded), true)
        .expect("mount both");
    assert_eq!(
        runtime.mounted_mod_ids().len(),
        2,
        "both sim+view and view-only mount when allowed: {:?}",
        runtime.mounted_mod_ids()
    );

    runtime
        .apply_policy(Some(&loaded), false)
        .expect("apply disallowed client mods");
    assert_eq!(
        runtime.mounted_mod_ids(),
        vec!["test.sim_with_view_hud".to_string()],
        "sim mode view module must stay mounted when client mods are off, while view-only unmounts"
    );

    let _ = std::fs::remove_dir_all(&tmp);
}
