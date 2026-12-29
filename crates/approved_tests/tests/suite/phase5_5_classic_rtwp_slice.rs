//! PR 5.5: Classic KOTOR combat (`kjk.kotor.classic_rtwp`, real time with
//! pause) as a playable vertical slice that can be switched on and off in the
//! middle of a fight.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use combat_api::{ModeAnimDriver, ModeCaps, ModeInputKind};
use fmt_odyssey::gui::{Control, Gui};
use mod_abi::view::cursor_icon;
#[cfg(feature = "rig")]
use mod_abi::view::{
    ViewEntity, ViewPointerState, ViewScreenPoint, WorldPickResult, cursor_mode, entity_flags,
    pick_flags, pick_kind, pick_object_kind, pointer_buttons, pointer_flags, screen_flags,
    ui_event_kind,
};
use script_ncs::vm::ObjectId;
use sim::action::Action;
use sim::combat::Outcome;
use sim::script::actions::{Action as ScriptAction, Queued};
use sim::{Level, Seat, SimId, SimWorld, Snapshot, StepReason, TickInput, TickRate, step};
use ui::bus::{BusValue, UiDataBus};
use ui::rtwp::{HudInput, QueuedSlot};
use ui::screens::hud;
use ui::vm::ViewModel;

const MOD_ID: &str = combat_rtwp::MOD_ID;
const MOD_INDEX: u16 = combat_rtwp::MOD_INDEX;

fn crowd(count: u32, fight: bool, row: u16) -> (Level, Snapshot) {
    approved_tests::init_stage_plugins();
    sim_probes::timing::crowd(count, fight, row)
}

fn classic_registry() -> sim::CombatModeRegistry {
    let mut builder = sim::CombatModeRegistry::builder();
    let _ = builder.register_builtin(MOD_INDEX, combat_rtwp::description());
    builder.build()
}

/// The world's component tables of the built-in Classic mode, in the order
/// `ClassicMode::description()` declares them.
const COMP_ACTOR: usize = 0;
const COMP_HUD: usize = 1;

/// The input tags of Classic combat.
const QUEUE_PUSH: u16 = 1;
const QUEUE_CANCEL: u16 = 2;
const TOGGLE_PAUSE: u16 = 6;

/// The `rtwp_actor` flag of a round that runs the front action of the
/// character's NWScript queue.
const FROM_SCRIPT: u32 = 1 << 5;

fn ui_data_dir() -> PathBuf {
    approved_tests::workspace().join("crates/game_rtwp_hud/src/ui_data")
}

fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// A world that steps on the authority at the default tick rate.
struct Run {
    world: SimWorld,
    tick: u64,
    last: Snapshot,
}

impl Run {
    /// The crowd fight of `sim_probes::timing::crowd`: 4 players who cannot die
    /// and 2 hostile Jedi, with the built-in Classic mode registered when
    /// `with_classic` is true.
    fn crowd(level: &Level, start: &Snapshot, with_classic: bool) -> Run {
        approved_tests::init_stage_plugins();
        let level = if with_classic {
            level.clone().with_combat_modes(classic_registry())
        } else {
            level.clone()
        };
        let world = SimWorld::from_snapshot(start, level).expect("world");
        Run {
            world,
            tick: start.tick,
            last: start.clone(),
        }
    }

    fn step(&mut self, input: &TickInput) -> &Snapshot {
        self.tick += 1;
        let dt = TickRate::default().msec(self.tick);
        self.last = step(&mut self.world, self.tick, input, dt, StepReason::Authority);
        &self.last
    }

    fn act(&mut self, action: Action) -> &Snapshot {
        let mut input = TickInput::default();
        input.act(Seat(0), action);
        self.step(&input)
    }

    /// Steps `n` times without input. A pause from the mod ends at once,
    /// so that the fight goes on.
    fn idle(&mut self, n: usize) -> &Snapshot {
        for _ in 0..n {
            if self.last.paused_by.is_some() {
                self.act(Action::Resume);
            } else {
                self.step(&TickInput::default());
            }
        }
        &self.last
    }

    fn row(&self, id: SimId) -> Option<Vec<u8>> {
        self.world
            .mod_components()
            .get(COMP_ACTOR, id)
            .map(<[u8]>::to_vec)
    }

    fn rows(&self, table: usize) -> usize {
        self.world.mod_components().table_len(table)
    }
}

fn switch(active: bool) -> Action {
    Action::SetModMode {
        mod_index: MOD_INDEX,
        active,
    }
}

fn mod_action(tag: u16, payload: Vec<u8>) -> Action {
    Action::Mod {
        mod_index: MOD_INDEX,
        tag,
        payload,
    }
}

/// The `queue_push` payload of an attack on `target`, for the party member
/// `member` when one is given.
fn attack(target: u32, member: Option<SimId>) -> Vec<u8> {
    let mut payload = vec![0u8; 20];
    payload[0] = 1;
    payload[4..8].copy_from_slice(&target.to_le_bytes());
    if let Some(member) = member {
        payload.extend(member.0.to_le_bytes());
    }
    payload
}

fn u16_at(row: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([row[at], row[at + 1]])
}

fn u32_at(row: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([row[at], row[at + 1], row[at + 2], row[at + 3]])
}

/// The `rtwp_actor` fields the tests read (`crates/combat_rtwp/src/state.rs`).
fn flags(row: &[u8]) -> u32 {
    u32_at(row, 4)
}
fn target(row: &[u8]) -> u32 {
    u32_at(row, 24)
}
fn rounds(row: &[u8]) -> u16 {
    u16_at(row, 36)
}
/// The kind and the target of each queued action.
fn queue(row: &[u8]) -> Vec<(u8, u32)> {
    (0..usize::from(row[38]))
        .map(|i| (row[40 + 16 * i], u32_at(row, 44 + 16 * i)))
        .collect()
}

/// The 4 players' bodies and the 2 hostile Jedi of the crowd.
fn sides(snapshot: &Snapshot) -> (Vec<SimId>, Vec<SimId>) {
    let party: Vec<SimId> = (0..4)
        .filter_map(|seat| snapshot.body(Seat(seat)).map(|body| body.id))
        .collect();
    let hostiles = snapshot
        .entities
        .iter()
        .filter(|entity| entity.fighter.is_some() && !party.contains(&entity.id))
        .map(|entity| entity.id)
        .collect();
    (party, hostiles)
}

fn hit_points(snapshot: &Snapshot) -> Vec<Option<i32>> {
    snapshot
        .entities
        .iter()
        .map(|entity| entity.fighter.map(|fighter| fighter.hp))
        .collect()
}

/// The hit points of every fighter together.
fn total_hit_points(snapshot: &Snapshot) -> i32 {
    hit_points(snapshot).into_iter().flatten().sum()
}

/// The blows the game itself struck, parried or deflected after tick `since`.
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

/// The built-in Classic mode declares the switchable combat mode, its 12
/// zero-time action inputs, its three components, its 14 settings, its
/// rulebook defaults, and its built-in HUD layers. While the mode is off,
/// registering it changes nothing in the simulation: a crowd fight with the
/// mode registered runs exactly as without it.
#[test]
fn manifest_package_and_no_change_while_off() {
    approved_tests::init_stage_plugins();
    let ui_dir = ui_data_dir();
    let desc = combat_rtwp::ClassicMode::default().description();
    assert_eq!(desc.id, MOD_ID);
    assert_eq!(desc.anim_driver, ModeAnimDriver::OdysseyNative);
    assert!(
        desc.switchable
            && desc.caps.contains(ModeCaps::COMBAT_ACTION)
            && desc.caps.contains(ModeCaps::COMBAT_AI)
            && desc.ground_nav
    );
    let action_inputs: Vec<_> = desc
        .inputs
        .iter()
        .filter(|input| matches!(input.kind, ModeInputKind::Action { .. }))
        .collect();
    assert!(action_inputs.len() >= 10, "expected >= 10 action inputs");
    for input in &action_inputs {
        assert!(
            matches!(
                input.kind,
                ModeInputKind::Action {
                    pause_run_zero_dt: true,
                    ..
                }
            ),
            "{}",
            input.input_id
        );
    }
    let settings: BTreeSet<&str> = desc.settings.iter().map(|s| s.key.as_str()).collect();
    for key in [
        "autopause_enemy_sighted",
        "autopause_round_end",
        "autopause_party_down",
        "auto_requeue",
        "combat_log",
        "free_item_per_round",
        "outcome_words",
    ] {
        assert!(settings.contains(key), "{key}");
    }
    let names: Vec<&str> = desc
        .components
        .iter()
        .map(|c| c.component_id.as_str())
        .collect();
    assert_eq!(names, ["rtwp_actor", "rtwp_hud_sync", "rtwp_party"]);

    // The rules live in the rulebook defaults.
    let book = rules::RuleBook::defaults();
    assert_eq!(book.rtwp.rounds.round_ms, 3000);
    assert_eq!(book.rtwp.rounds.stagger_ms, 1500);
    assert_eq!(book.rtwp.pauses.enemy_sighted_pause_m, 30.0);
    assert_eq!(book.rtwp.rolls.ranged_close_m, 5.0);
    assert_eq!(book.rtwp.rolls.ranged_close_tsl_m, 5.0);
    assert_eq!(book.rtwp.rolls.sneak_range_m, 10.0);
    assert_eq!(book.rtwp.rolls.sneak_facing_deg, 45.0);
    assert_eq!(book.rtwp.rolls.dodge_cap, 10);
    assert_eq!(book.rtwp.rolls.bbd_reflect_margin, 6);

    // The built-in HUD layer applies to KOTOR's controls and adds the round bar,
    // the reticle and the queue count.
    let mut ui_tokens = (**ui::tokens::UiTokens::embedded()).clone();
    ui_tokens
        .apply_override_json(
            MOD_ID,
            &read(&ui_dir.join("tokens.json")),
            &mut BTreeMap::new(),
            &mut Vec::new(),
        )
        .expect("the built-in tokens");
    let mut hud_tags: Vec<String> = [
        "LBL_QUEUE0",
        "LBL_QUEUE1",
        "LBL_QUEUE2",
        "LBL_QUEUE3",
        "BTN_CLEARONE",
        "BTN_CLEARALL",
        "LBL_CMBTMODEMSG",
        "TB_PAUSE",
        "TB_SOLO",
        "TB_STEALTH",
        "BTN_SWAPWEAPONS",
    ]
    .into_iter()
    .map(str::to_string)
    .collect();
    for i in 0..3 {
        hud_tags.push(format!("BTN_TARGET{i}"));
        hud_tags.push(format!("LBL_TARGET{i}"));
        hud_tags.push(format!("BTN_TARGETUP{i}"));
        hud_tags.push(format!("BTN_TARGETDOWN{i}"));
    }
    for i in 0..6 {
        hud_tags.push(format!("BTN_ACTION{i}"));
        hud_tags.push(format!("LBL_ACTION{i}"));
        hud_tags.push(format!("BTN_ACTIONUP{i}"));
        hud_tags.push(format!("BTN_ACTIONDOWN{i}"));
    }
    let mut gui = Gui {
        tag: "mipc28x6".into(),
        extent: Default::default(),
        border: None,
        color: None,
        alpha: None,
        controls: hud_tags
            .iter()
            .map(|tag| Control {
                tag: tag.clone(),
                ..Control::default()
            })
            .collect(),
        unread: Vec::new(),
    };
    let layer = ui_dir.join("mipc28x6_tsl.toml");
    let (conflicts, errors) = ui::layout_files::apply_mod_layers(
        &mut gui,
        "mipc28x6",
        &[(MOD_ID, layer.as_path())],
        &ui_tokens.as_layout_tokens(),
        &mut |name| Err(format!("no part {name}")),
    );
    assert!(conflicts.is_empty(), "{conflicts:?}");
    assert!(errors.is_empty(), "{errors:?}");
    for tag in ["PB_RTWP_ROUND", "LBL_RTWP_RETICLE", "LBL_RTWP_QUEUED"] {
        assert!(gui.controls.iter().any(|c| c.tag == tag), "{tag}");
    }

    // Verify visibility across mode-off, mode-on with no message, mode-on
    // paused, and mode-on in combat (unhide + when_mode_active + the view's
    // `banner_on` on LBL_CMBTMODEMSG).
    let eval_hidden = |gui: &Gui, tag: &str, vm: &ViewModel| {
        let control = gui.find(tag).unwrap_or_else(|| panic!("missing {tag}"));
        let mut st = hud::state(control, vm);
        vm.bus.apply_bindings(control, &mut st);
        st.hidden
    };
    let mut vm_off = ViewModel::default();
    vm_off.bus.populate_modes([MOD_ID], std::iter::empty());
    let mut vm_on = ViewModel::default();
    vm_on.bus.populate_modes([MOD_ID], [MOD_ID]);
    vm_on.bus.populate_mode_parts(Some(MOD_ID), true);
    vm_on.bus.populate_core(None, None, false, false);
    let mut vm_paused = ViewModel::default();
    vm_paused.bus.populate_modes([MOD_ID], [MOD_ID]);
    vm_paused.bus.populate_mode_parts(Some(MOD_ID), true);
    vm_paused.bus.populate_core(None, None, false, true);
    vm_paused.bus.set_mod(
        MOD_ID,
        "banner",
        BusValue::Text("PAUSED: Enemy Sighted".into()),
    );
    vm_paused
        .bus
        .set_mod(MOD_ID, "banner_strref", BusValue::Int(48385));
    vm_paused
        .bus
        .set_mod(MOD_ID, "banner_on", BusValue::Bool(true));
    let mut vm_combat = vm_on.clone();
    vm_combat
        .bus
        .set_mod(MOD_ID, "in_combat", BusValue::Bool(true));
    vm_combat
        .bus
        .set_mod(MOD_ID, "banner_on", BusValue::Bool(true));
    for tag in ["LBL_QUEUE0", "LBL_QUEUE3", "BTN_CLEARONE", "BTN_CLEARALL"] {
        assert!(eval_hidden(&gui, tag, &vm_off), "{tag} hidden when off");
        assert!(
            eval_hidden(&gui, tag, &vm_on),
            "{tag} hidden out of combat when queue is empty"
        );
        assert!(
            !eval_hidden(&gui, tag, &vm_combat),
            "{tag} shown when in combat or actions queued"
        );
    }
    assert!(
        eval_hidden(&gui, "LBL_CMBTMODEMSG", &vm_off),
        "banner hidden when off"
    );
    assert!(
        eval_hidden(&gui, "LBL_CMBTMODEMSG", &vm_on),
        "banner hidden with no message"
    );
    assert!(
        !eval_hidden(&gui, "LBL_CMBTMODEMSG", &vm_paused),
        "banner shown when paused"
    );
    assert!(
        !eval_hidden(&gui, "LBL_CMBTMODEMSG", &vm_combat),
        "banner shown in combat mode, as KOTOR keeps its combat mode message up"
    );
    // The paused banner shows the game's own words by their string number.
    let control = gui.find("LBL_CMBTMODEMSG").expect("LBL_CMBTMODEMSG");
    let mut paused_state = hud::state(control, &vm_paused);
    vm_paused.bus.apply_bindings(control, &mut paused_state);
    assert_eq!(paused_state.strref, Some(48385));
    assert_eq!(paused_state.text, None);

    // Real-time (JA) mode keeps `TB_SOLO` and `TB_STEALTH` visible and lit
    // while solo / stealth are active even with Classic RTwP's built-in
    // `mipc28x6` layer applied, and hides them when inactive.
    let mut vm_off_active = vm_off.clone();
    vm_off_active.hud = Some(ui::vm::HudView {
        solo: true,
        stealth: true,
        can_stealth: true,
        ..Default::default()
    });
    let mut vm_on_can_stealth = vm_on.clone();
    vm_on_can_stealth.hud = Some(ui::vm::HudView {
        can_stealth: true,
        ..Default::default()
    });
    let eval_state = |gui: &Gui, tag: &str, vm: &ViewModel| {
        let control = gui.find(tag).unwrap_or_else(|| panic!("missing {tag}"));
        let mut st = hud::state(control, vm);
        vm.bus.apply_bindings(control, &mut st);
        st
    };
    let k1_layer = ui_dir.join("mipc28x6_k1.toml");
    for (name, layer_path) in [("k1", k1_layer.as_path()), ("tsl", layer.as_path())] {
        let mut test_gui = Gui {
            tag: "mipc28x6".into(),
            extent: fmt_odyssey::gui::Rect {
                left: 0,
                top: 0,
                width: 800,
                height: 600,
            },
            border: None,
            color: None,
            alpha: None,
            controls: hud_tags
                .iter()
                .map(|tag| Control {
                    tag: tag.clone(),
                    extent: match tag.as_str() {
                        "TB_SOLO" => fmt_odyssey::gui::Rect {
                            left: 650,
                            top: 559,
                            width: 36,
                            height: 36,
                        },
                        "TB_STEALTH" => fmt_odyssey::gui::Rect {
                            left: 610,
                            top: 559,
                            width: 36,
                            height: 36,
                        },
                        _ => Default::default(),
                    },
                    ..Control::default()
                })
                .collect(),
            unread: Vec::new(),
        };
        let (conflicts, errors) = ui::layout_files::apply_mod_layers(
            &mut test_gui,
            "mipc28x6",
            &[(MOD_ID, layer_path)],
            &ui_tokens.as_layout_tokens(),
            &mut |part| Err(format!("no part {part}")),
        );
        assert!(conflicts.is_empty(), "{name}: {conflicts:?}");
        assert!(errors.is_empty(), "{name}: {errors:?}");
        for tag in ["TB_SOLO", "TB_STEALTH"] {
            assert!(
                eval_state(&test_gui, tag, &vm_off).hidden,
                "{name}: {tag} hidden in JA mode when off"
            );
            let active = eval_state(&test_gui, tag, &vm_off_active);
            assert!(
                !active.hidden && active.selected,
                "{name}: {tag} shown lit in JA mode when active"
            );
        }
        assert_eq!(
            hud::hover_tag_at(&test_gui, &vm_off, [668.0, 577.0]).as_deref(),
            None,
            "{name}: TB_SOLO not hovered in JA mode when off"
        );
        assert_eq!(
            hud::hover_tag_at(&test_gui, &vm_off_active, [668.0, 577.0]).as_deref(),
            Some("TB_SOLO"),
            "{name}: TB_SOLO hovered in JA mode when active"
        );
        assert_eq!(
            hud::hover_tag_at(&test_gui, &vm_off_active, [628.0, 577.0]).as_deref(),
            Some("TB_STEALTH"),
            "{name}: TB_STEALTH hovered in JA mode when active"
        );
        assert!(
            !hud::solo_at(&test_gui, &vm_off, [668.0, 577.0]),
            "{name}: TB_SOLO not clickable in JA mode when off"
        );
        assert!(
            hud::solo_at(&test_gui, &vm_off_active, [668.0, 577.0]),
            "{name}: TB_SOLO clickable in JA mode when active"
        );
        assert!(
            !eval_state(&test_gui, "TB_SOLO", &vm_on).hidden,
            "{name}: TB_SOLO shown in Classic mode"
        );
        assert!(
            eval_state(&test_gui, "TB_STEALTH", &vm_on).hidden,
            "{name}: TB_STEALTH hidden in Classic mode without stealth capability"
        );
        assert!(
            !eval_state(&test_gui, "TB_STEALTH", &vm_on_can_stealth).hidden,
            "{name}: TB_STEALTH shown in Classic mode with stealth capability"
        );
    }

    // If real K1 / TSL game installs are available, apply each game's paired
    // built-in `mipc28x6` layer directly to its stock HUD layout and require zero errors.
    let discovery = approved_tests::discovery();
    for (game, layout_resref, game_layer) in [
        (vfs::Game::Kotor1, "mipc28x6", k1_layer.as_path()),
        (vfs::Game::Kotor2, "mipc28x6_p", layer.as_path()),
    ] {
        if discovery.get(game).is_none() {
            continue;
        }
        let assets = ui::assets::GuiAssets::open(&discovery, game).expect("open install");
        let mut stock_gui = assets
            .layout(layout_resref)
            .unwrap_or_else(|e| panic!("{}: stock {layout_resref} failed: {e}", game.key()));
        let (stock_conflicts, stock_errors) = ui::layout_files::apply_mod_layers(
            &mut stock_gui,
            "mipc28x6",
            &[(MOD_ID, game_layer)],
            &ui_tokens.as_layout_tokens(),
            &mut |name| Err(format!("no part {name}")),
        );
        assert!(
            stock_conflicts.is_empty(),
            "{}: {stock_conflicts:?}",
            game.key()
        );
        assert!(stock_errors.is_empty(), "{}: {stock_errors:?}", game.key());
    }

    // While the mode is off, nothing differs from a game without the mode.
    let (level, start) = crowd(6, true, 0);
    let mut plain = Run::crowd(&level, &start, false);
    let mut modded = Run::crowd(&level, &start, true);
    for _ in 0..300 {
        let tick = plain.tick + 1;
        let expected = plain.step(&TickInput::default()).first_party_hash();
        let got = modded.step(&TickInput::default()).first_party_hash();
        assert_eq!(got, expected, "tick {tick}");
    }
    assert_eq!(modded.rows(COMP_ACTOR) + modded.rows(COMP_HUD), 0);
}

/// While the game is paused, the player queues an attack for the leader
/// and one for a companion, then cancels the leader's. Each order changes
/// only the queues: no time passes and no character moves.
#[test]
fn paused_queue_edits_take_no_time() {
    approved_tests::init_stage_plugins();
    let (level, mut start) = crowd(7, true, 0);
    let (party, hostiles) = sides(&start);
    let companion = hostiles[2];
    if let Some(ent) = start.entities.iter_mut().find(|e| e.id == companion) {
        if let Some(f) = ent.fighter.as_mut() {
            f.mind.leader = Some(Seat(0));
            f.faction = Some(sim::combat::sheet::factions::PLAYER);
        }
        if let Some(s) = ent.sheet.as_mut() {
            s.flags |= sim::combat::sheet::flags::IMMORTAL;
        }
    }
    let mut run = Run::crowd(&level, &start, true);
    run.act(switch(true));
    run.idle(5);
    let paused = run.act(Action::Break).clone();
    assert!(paused.paused_by.is_some());
    let still = |snapshot: &Snapshot| {
        snapshot
            .entities
            .iter()
            .map(|entity| (entity.id, entity.position))
            .collect::<Vec<_>>()
    };

    let foe = hostiles[0];
    let leader = party[0];
    let other_player = party[1];
    let leader_before = queue(&run.row(leader).expect("the leader's row")).len();
    let other_before = queue(&run.row(other_player).expect("other player's row")).len();
    let orders = [
        mod_action(QUEUE_PUSH, attack(foe.0, None)),
        mod_action(QUEUE_PUSH, attack(foe.0, Some(companion))),
        // Seat 0 may not queue on another player's character (Phase D ownership).
        mod_action(QUEUE_PUSH, attack(foe.0, Some(other_player))),
        mod_action(QUEUE_PUSH, attack(hostiles[1].0, None)),
        mod_action(
            QUEUE_CANCEL,
            vec![u8::try_from(leader_before).expect("a slot")],
        ),
    ];
    for order in orders {
        let after = run.act(order);
        assert_eq!(after.time_ms, paused.time_ms);
        assert_eq!(still(after), still(&paused));
        assert!(after.paused_by.is_some());
    }
    let leader_queue = queue(&run.row(leader).expect("the leader's row"));
    assert_eq!(leader_queue.len(), leader_before + 1);
    assert_eq!(leader_queue.last(), Some(&(1, hostiles[1].0)));
    let companion_queue = queue(&run.row(companion).expect("a companion's row"));
    assert_eq!(companion_queue, vec![(1, foe.0)]);
    assert_eq!(target(&run.row(companion).expect("row")), foe.0);
    assert_eq!(
        queue(&run.row(other_player).expect("other player's row")).len(),
        other_before,
        "Seat 0 must not queue onto another seat's avatar"
    );
}

/// With the mode on, every fighter runs 3-second rounds whose d20 attacks
/// change hit points. Two worlds from the same start stay identical step
/// by step, and a world loaded from a snapshot in the middle of the fight
/// goes on exactly as the one it was saved from.
#[test]
fn rounds_roll_d20_and_replay_deterministically() {
    approved_tests::init_stage_plugins();
    let (level, start) = crowd(6, true, 0);
    let mut a = Run::crowd(&level, &start, true);
    let mut b = Run::crowd(&level, &start, true);
    let switched = a.act(switch(true)).clone();
    b.act(switch(true));
    for _ in 0..400 {
        let tick = a.tick + 1;
        let one = a.idle(1).hash();
        assert_eq!(b.idle(1).hash(), one, "tick {tick}");
    }
    assert!(total_hit_points(&a.last) < total_hit_points(&switched));
    let (_, hostiles) = sides(&start);
    for foe in &hostiles {
        let row = a.row(*foe).expect("a hostile's row");
        assert!(rounds(&row) >= 1, "{foe:?} fought no round");
    }
    // Verify the compact 32-byte `rtwp_hud_sync` rows are replicated in snapshots.
    let hud_section = a
        .last
        .mod_components
        .iter()
        .find(|sec| sec.mod_id == MOD_ID && sec.component_id == "rtwp_hud_sync")
        .expect("rtwp_hud_sync section replicated");
    assert_eq!(hud_section.rows.len(), 6);
    for (_, bytes) in &hud_section.rows {
        assert_eq!(bytes.len(), 32);
        assert_eq!(bytes[0], 1);
    }

    // Settle any transient in-flight `ModNavGoals` walk before testing snapshot
    // restore determinism (`ModNavGoals` persistence is tracked for PR 5.7a).
    for _ in 0..200 {
        let any_moving = a
            .last
            .entities
            .iter()
            .any(|e| e.fighter.is_some_and(|f| f.mind.moving));
        if !any_moving {
            break;
        }
        let tick = a.tick + 1;
        let one = a.idle(1).hash();
        assert_eq!(b.idle(1).hash(), one, "settle tick {tick}");
    }

    let saved = a.last.clone();
    let mut loaded = Run::crowd(&level, &saved, true);
    for _ in 0..200 {
        let tick = a.tick + 1;
        let one = a.idle(1).hash();
        assert_eq!(loaded.idle(1).hash(), one, "tick {tick}");
    }

    // Recording made with Classic mode carries `CMB1`, replays on a level with
    // Classic mode, and is refused on a level without Classic mode.
    let mut rec = sim::Recorder::new(60, saved.clone(), a.world.level(), 10, Vec::new());
    let next = a.idle(1).clone();
    rec.record(16, &TickInput::default(), &next);
    let encoded = rec.finish_encoded(&next);
    let decoded = sim::Recording::decode(&encoded).expect("decode CMB1 recording");
    assert_eq!(
        decoded.combat_modes,
        Some(a.world.level().combat_modes().mode_versions())
    );
    assert!(decoded.check_level(a.world.level()).is_ok());
    let plain_err = decoded
        .check_level(&level)
        .expect_err("level without Classic mode must refuse CMB1 recording");
    assert!(
        plain_err.contains(MOD_ID),
        "error should name missing mode: {plain_err}"
    );
}

/// A hostile character whose NWScript queue holds an attack fights the
/// character that the script names, in rounds that come from its script.
#[test]
fn script_queue_drives_hostile_rounds() {
    approved_tests::init_stage_plugins();
    let (level, mut start) = crowd(7, true, 0);
    let (party, hostiles) = sides(&start);
    let companion = hostiles[2];
    if let Some(ent) = start.entities.iter_mut().find(|e| e.id == companion) {
        if let Some(f) = ent.fighter.as_mut() {
            f.mind.leader = Some(Seat(0));
            f.faction = Some(sim::combat::sheet::factions::PLAYER);
        }
        if let Some(s) = ent.sheet.as_mut() {
            s.flags |= sim::combat::sheet::flags::IMMORTAL;
        }
    }
    let mut run = Run::crowd(&level, &start, true);
    let (foe, victim) = (hostiles[0], party[3]);
    let mut scripts = run.world.script_state().clone();
    scripts.actions.insert(
        foe.0,
        vec![Queued {
            action: ScriptAction::Attack {
                target: ObjectId(victim.0),
                passive: false,
            },
            started_ms: None,
        }],
    );
    run.world.set_script_state(scripts);
    run.act(switch(true));
    let mut from_script = false;
    for _ in 0..300 {
        run.idle(1);
        let row = run.row(foe).expect("the hostile's row");
        from_script |= flags(&row) & FROM_SCRIPT != 0;
    }
    assert!(from_script, "no round came from the script");
    assert_eq!(target(&run.row(foe).expect("row")), victim.0);

    // Player-queued companion commands always take priority over the
    // companion's NWScript queue and are never clobbered.
    let mut scripts = run.world.script_state().clone();
    scripts.actions.insert(
        companion.0,
        vec![Queued {
            action: ScriptAction::Attack {
                target: ObjectId(hostiles[0].0),
                passive: false,
            },
            started_ms: None,
        }],
    );
    run.world.set_script_state(scripts);
    run.act(Action::Break);
    run.act(mod_action(
        QUEUE_PUSH,
        attack(hostiles[1].0, Some(companion)),
    ));
    let comp_row = run.row(companion).expect("companion row");
    assert_eq!(target(&comp_row), hostiles[1].0);
    assert_eq!(queue(&comp_row).first(), Some(&(1, hostiles[1].0)));
}

/// One frame of the view module with the mode on, the game paused for an
/// enemy sighting, the cursor over a hostile character and a click on the
/// second queue slot.
/// The Classic HUD publisher fills the queue pictures, queue count, round bar
/// and pause/combat banners on `UiDataBus`, and clamps a slightly ahead
/// `round_start_ms` to 0 instead of wrapping.
#[test]
fn classic_hud_queue_round_and_banners() {
    approved_tests::init_stage_plugins();
    let mut bus = UiDataBus::default();
    let base = HudInput {
        view_ms: 2500,
        tsl: false,
        paused: true,
        pause_reason: Some(1),
        in_round: true,
        auto_attack: false,
        closing: false,
        move_cancelled_at: None,
        queue_len: 2,
        queue: [
            QueuedSlot { kind: 1, row: 0 },
            QueuedSlot { kind: 3, row: 0 },
            QueuedSlot::default(),
            QueuedSlot::default(),
        ],
        round_start_ms: 1000,
        round_ms: 3000,
        debug_overlay: false,
        clear_debug: false,
    };
    ui::rtwp::publish(&mut bus, MOD_ID, &base);
    let get = |bus: &UiDataBus, key: &str| bus.get(&format!("mod:{MOD_ID}:{key}")).cloned();
    let icon = |name: &str| BusValue::Icon(Some(name.to_string()));
    let text = |value: &str| BusValue::Text(value.to_string());
    let expected = [
        ("queue0", icon("i_attack")),
        ("queue1", icon(cursor_icon::USE)),
        ("queue2", BusValue::Icon(None)),
        ("queue_count", text("2")),
        ("round", BusValue::Ratio(1500.0, 3000.0)),
        ("in_combat", BusValue::Bool(true)),
        ("banner", text("PAUSED: Enemy Sighted")),
        ("banner_strref", BusValue::Int(48385)),
        ("banner_on", BusValue::Bool(true)),
    ];
    for (key, value) in &expected {
        assert_eq!(get(&bus, key).as_ref(), Some(value), "{key}");
    }

    let resumed = HudInput {
        paused: false,
        pause_reason: None,
        ..base
    };
    ui::rtwp::publish(&mut bus, MOD_ID, &resumed);
    assert_eq!(get(&bus, "banner"), Some(text("Combat mode engaged.")));
    assert_eq!(get(&bus, "banner_strref"), Some(BusValue::Int(48208)));

    let ahead = HudInput {
        view_ms: 900,
        ..resumed
    };
    ui::rtwp::publish(&mut bus, MOD_ID, &ahead);
    assert_eq!(get(&bus, "round"), Some(BusValue::Ratio(0.0, 3000.0)));
}

/// The native Classic HUD frees the cursor and shows the attack cursor over a
/// selected hostile character. A left click there queues an attack, a click on
/// a queue slot cancels it, and left-clicking empty ground sends no `click_move`.
#[cfg(feature = "rig")]
#[test]
fn classic_hud_cursor_clicks_and_reticle() {
    approved_tests::init_stage_plugins();
    use game_rtwp_hud::rows::HudSync;
    use game_rtwp_hud::{ClassicFrameInput, RtwpHudState};

    let hostile = 2;
    let entity = |id: u32, side: u32| ViewEntity {
        id,
        flags: entity_flags::ALIVE | entity_flags::FIGHTER | side,
        ..ViewEntity::default()
    };
    let make_host = |pick: WorldPickResult| {
        approved_tests::MockClassicHost {
            entities: vec![
                entity(1, entity_flags::PARTY),
                entity(hostile, entity_flags::HOSTILE),
            ],
            pick: Some(pick),
            los: true,
            ..Default::default()
        }
        .with_projector(|_: [f32; 3]| {
            Some(ViewScreenPoint {
                x: 320.0,
                y: 200.0,
                nx: 0.4,
                ny: 0.33,
                depth: 3.0,
                flags: screen_flags::IN_FRONT | screen_flags::ON_SCREEN,
            })
        })
    };
    let mut hud_bytes = [0u8; 32];
    hud_bytes[0] = 1;
    hud_bytes[1] = 1;
    hud_bytes[2] = 2;
    hud_bytes[4] = 1;
    hud_bytes[5] = 3;
    hud_bytes[20..24].copy_from_slice(&1000u32.to_le_bytes());
    hud_bytes[24..26].copy_from_slice(&3000u16.to_le_bytes());
    let hud_row = HudSync::decode(&hud_bytes);

    let pointer = ViewPointerState {
        cursor_x: 400.0,
        cursor_y: 300.0,
        window_w: 800.0,
        window_h: 600.0,
        scale_factor: 1.0,
        buttons_held: pointer_buttons::LEFT,
        buttons_pressed: pointer_buttons::LEFT,
        flags: pointer_flags::IN_WINDOW | pointer_flags::CURSOR_VISIBLE,
        ..ViewPointerState::default()
    };

    let mut state = RtwpHudState::default();
    let mut bus = UiDataBus::default();
    let mut sent: Vec<(String, Vec<u8>)> = Vec::new();
    let ui_events = [(ui_event_kind::CLICK, "rtwp_queue_cancel".to_string(), 1)];
    let host = make_host(WorldPickResult {
        hit_kind: pick_kind::ACTOR,
        entity_id: hostile,
        object_kind: pick_object_kind::CREATURE,
        flags: pick_flags::HOSTILE,
        world_pos: [3.0, 0.0, 1.0],
        ..WorldPickResult::default()
    });
    let frame = ClassicFrameInput {
        view_ms: 2500,
        dt_secs: 0.016,
        own_entity: 1,
        target_entity: hostile,
        tsl: false,
        paused: true,
        in_combat: false,
        debug_overlay: false,
        pointer,
        camera_pos: Some([-5.0, 0.0, 2.0]),
        view_pressed_mask: 0,
        ui_events: &ui_events,
        pause_reason_notice: Some(1),
        hud_row,
    };
    let out = state.step_frame(MOD_ID, &frame, &host, &mut bus, |id, payload| {
        sent.push((id.to_string(), payload));
    });
    assert_eq!(out.cursor_mode, cursor_mode::FREE_RMB_ORBIT);
    assert_eq!(out.cursor_icon, cursor_icon::ATTACK);
    let get = |bus: &UiDataBus, key: &str| bus.get(&format!("mod:{MOD_ID}:{key}")).cloned();
    assert_eq!(
        get(&bus, "reticle_icon"),
        Some(BusValue::Icon(Some("hostilereticle".to_string())))
    );
    assert_eq!(
        get(&bus, "reticle"),
        Some(BusValue::Vec2 {
            x: 320.0,
            y: 200.0,
            visible: true,
        })
    );
    let push = attack(2, None);
    assert_eq!(
        sent,
        vec![
            ("queue_cancel".to_string(), vec![1u8]),
            ("queue_push".to_string(), push),
        ]
    );

    // Left-clicking empty ground never emits `click_move`.
    let ground_host = make_host(WorldPickResult {
        hit_kind: pick_kind::GROUND,
        entity_id: mod_abi::NO_ID,
        walkable: 1,
        world_pos: [4.5, -2.0, 0.0],
        ..WorldPickResult::default()
    });
    let ground_frame = ClassicFrameInput {
        paused: false,
        ui_events: &[],
        pause_reason_notice: None,
        ..frame
    };
    sent.clear();
    state.step_frame(
        MOD_ID,
        &ground_frame,
        &ground_host,
        &mut bus,
        |id, payload| {
            sent.push((id.to_string(), payload));
        },
    );
    assert!(sent.is_empty(), "empty ground click must not emit actions");
}

/// Engine `Action::Break` / `Action::Resume` pause and resume cleanly in
/// Classic mode, and retired mod tag 6 (`toggle_pause`) is ignored both when
/// the mode is off and when it is on.
#[test]
fn engine_pause_and_retired_toggle_pause_tag() {
    approved_tests::init_stage_plugins();
    let (level, start) = crowd(6, true, 0);
    let mut run = Run::crowd(&level, &start, true);

    // Retired tag 6 does nothing when mode is off.
    let still_live = run.act(mod_action(TOGGLE_PAUSE, Vec::new()));
    assert!(
        still_live.paused_by.is_none(),
        "retired TOGGLE_PAUSE tag must be ignored while classic mode is off"
    );

    // Mode on: retired tag 6 still does nothing; engine Break/Resume control pause.
    run.act(switch(true));
    run.idle(3);
    assert!(run.last.paused_by.is_none());
    assert!(
        run.act(mod_action(TOGGLE_PAUSE, Vec::new()))
            .paused_by
            .is_none(),
        "retired TOGGLE_PAUSE tag must not pause in classic mode"
    );
    assert!(run.act(Action::Break).paused_by.is_some());
    assert!(
        run.act(mod_action(TOGGLE_PAUSE, vec![2]))
            .paused_by
            .is_some(),
        "retired TOGGLE_PAUSE tag must not resume in classic mode"
    );
    assert!(run.act(Action::Resume).paused_by.is_none());
}

/// In a running fight, the first player switches from the game's own
/// combat to classic combat and back. Classic combat starts at once
/// without an "enemy sighted" pause, gives every fighter a row, and its
/// rounds change hit points while the game's own blows stop. Switched off,
/// the module removes its rows and the game's own combat goes on.
#[test]
fn live_switch_between_game_combat_and_classic_combat() {
    approved_tests::init_stage_plugins();
    let (level, start) = crowd(6, true, 0);
    let mut run = Run::crowd(&level, &start, true);
    let fighting = loop {
        let snapshot = run.idle(1).clone();
        if blows_since(&snapshot, start.tick) > 0 {
            break snapshot;
        }
        assert!(run.tick < start.tick + 4000, "the crowd never fought");
    };

    let switched = run.act(switch(true)).clone();
    assert_eq!(switched.active_sim_modes, vec![MOD_INDEX]);
    assert_eq!(hit_points(&switched), hit_points(&fighting));
    assert_eq!(run.rows(COMP_ACTOR), 6);
    assert_eq!(run.rows(COMP_HUD), 6);
    let first = run.step(&TickInput::default()).clone();
    assert!(first.paused_by.is_none(), "the switch paused the game");

    let classic = run.idle(500).clone();
    assert!(total_hit_points(&classic) < total_hit_points(&switched));

    // Pause in classic mode, then switch off: per Phase C/D (case 2), switching
    // never forces a resume, clears the mod's pause reason and rows, and keeps
    // HP/positions intact; resuming afterward restores real-time combat cleanly.
    let paused_classic = run.act(Action::Break).clone();
    assert!(paused_classic.paused_by.is_some());

    let restored = run.act(switch(false)).clone();
    assert!(restored.active_sim_modes.is_empty());
    assert!(
        restored.paused_by.is_some(),
        "switching off classic combat while paused must keep the pause (Phase C case 2)"
    );
    assert_eq!(
        run.world.mod_pause_reason(),
        None,
        "switching off classic combat must clear the mod's pause reason"
    );
    assert_eq!(hit_points(&restored), hit_points(&paused_classic));
    assert_eq!(run.rows(COMP_ACTOR) + run.rows(COMP_HUD), 0);
    let resumed = run.act(Action::Resume).clone();
    assert!(resumed.paused_by.is_none(), "explicit resume must unpause");
    let restored_from = run.tick;
    let fought_again = (0..4000).any(|_| blows_since(run.idle(1), restored_from) > 0);
    assert!(fought_again, "the game's combat never came back");
}

/// R14 of PARITY-FIXES.md. A player with a lightsaber queues an attack on a
/// hostile soldier 21 m away across the open arena. The player runs to the
/// soldier. In one second of game time, the distance between them falls by
/// at least 3 m, and the player covers at least 3 m. A pause the mod raises
/// on the way ends at once, so the test times only the run. The Enemy
/// Sighted pause itself is tested with R15.
#[test]
fn queued_attack_runs_to_a_far_target() {
    approved_tests::init_stage_plugins();
    let (mut run, player, hostiles) = approach_run(&[[6.0, -10.0, 0.0]]);
    let sith = hostiles[0];
    let start = run
        .act(mod_action(QUEUE_PUSH, attack(sith.0, None)))
        .clone();
    let (player_from, gap_from) = (
        at(&start, player),
        apart(at(&start, player), at(&start, sith)),
    );
    assert!(gap_from > 20.5, "the soldier starts {gap_from:.2} m away");
    let mut steps = 0;
    while run.last.time_ms < start.time_ms + 1000 {
        run.idle(1);
        steps += 1;
        assert!(steps < 400, "one second of game time never passed");
    }
    let end = run.last.clone();
    let gap_to = apart(at(&end, player), at(&end, sith));
    let covered = apart(at(&end, player), player_from);
    assert!(
        gap_from - gap_to >= 3.0,
        "the gap fell from {gap_from:.2} m to {gap_to:.2} m"
    );
    assert!(covered >= 3.0, "the player ran {covered:.2} m");
}

/// R14 with the pause rules on, after the R15 fix. Three hostile soldiers
/// stand 21 to 23 m from the player, and all three are in view when the
/// mode turns on. The player queues an attack on one of them and runs to
/// it. Before the R15 fix, each soldier paused the game as it came within
/// 20 m of the player, so the run stopped again a moment after each resume.
/// Now the party remembers that it has seen an enemy, so the game does not
/// pause during the run. In one second of game time, with no pause ended
/// by hand, the player covers at least 3 m.
#[test]
fn queued_attack_runs_on_with_the_pause_rules_on() {
    approved_tests::init_stage_plugins();
    let soldiers = [[6.0, -10.0, 0.0], [7.0, -8.0, 0.0], [7.0, -12.0, 0.0]];
    let (mut run, player, hostiles) = approach_run(&soldiers);
    assert_eq!(hostiles.len(), soldiers.len());
    let start = run
        .act(mod_action(QUEUE_PUSH, attack(hostiles[0].0, None)))
        .clone();
    let mut pauses = 0;
    let mut steps = 0;
    while run.last.time_ms < start.time_ms + 1000 {
        if run.last.paused_by.is_some() {
            pauses += 1;
            run.act(Action::Resume);
        } else {
            run.step(&TickInput::default());
        }
        steps += 1;
        assert!(steps < 400, "one second of game time never passed");
    }
    assert_eq!(pauses, 0, "the game paused during the run");
    let covered = apart(at(&run.last, player), at(&start, player));
    assert!(covered >= 3.0, "the player ran {covered:.2} m");
}

/// Where `id` stands in `snapshot`.
fn at(snapshot: &Snapshot, id: SimId) -> [f32; 3] {
    snapshot.get(id).expect("a body").position
}

/// The distance between two points on the ground, in metres.
fn apart(a: [f32; 3], b: [f32; 3]) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)).sqrt()
}

/// The open arena of R14 with the mod switched on. The player is a Jedi
/// with a lightsaber at (-15, -10), and a hostile soldier stands at each
/// point of `soldiers`. Returns the run, the player, and the soldiers.
fn approach_run(soldiers: &[[f32; 3]]) -> (Run, SimId, Vec<SimId>) {
    use sim::combat::sheet::{Sheet, factions};
    use sim::module::{ObjectData, Placement, Repute, Spot};

    let ground = approved_tests::proving_ground();
    let mut data = (**ground.module().expect("the proving ground's module")).clone();
    data.entry = Spot {
        position: [-15.0, -10.0, 0.0],
        yaw: 0.0,
    };
    let mut soldier = Sheet::dev_soldier();
    soldier.faction = factions::HOSTILE_1;
    data.placements = soldiers
        .iter()
        .map(|&spot| Placement::Own(ObjectData::creature("sith", "sith", spot, soldier)))
        .collect();
    data.repute = Repute::at_war([factions::PLAYER, factions::HOSTILE_1]);
    let level = approved_tests::arena()
        .with_module(data)
        .with_combat_modes(classic_registry());
    let config = sim::WorldConfig {
        sheet: Sheet::dev_jedi(),
        ..sim::WorldConfig::one_seat()
    };
    let mut world = SimWorld::new(config, level).expect("an arena world");
    let last = world.snapshot();
    let mut run = Run {
        world,
        tick: 0,
        last,
    };
    let (party, hostiles) = sides(&run.last);
    run.act(switch(true));
    run.idle(1);
    (run, party[0], hostiles)
}

/// Regression test for report 102813: bashing a locked door through Classic
/// RTwP works while paused (queues into the HUD queue without advancing time),
/// resolves closed-door LOS cleanly (not occluded by the door's own brush),
/// swings, damages through `Battering` / `world::objects`, breaks and opens the
/// door, clears the queue, and never fires Enemy Sighted or Target Defeated.
#[test]
fn rtwp_bash_locked_door_queues_while_paused_and_breaks_open() {
    approved_tests::init_stage_plugins();
    let ground = approved_tests::proving_ground();
    let mut data = (**ground.module().expect("proving ground module")).clone();
    // Configure the proving ground's real door (index 0, with collision brush)
    // as locked and bashable with 15 HP and 0 hardness so a Jedi breaks it in
    // one or two rounds.
    let door_pos = match &mut data.placements[0] {
        sim::module::Placement::Own(obj) => {
            obj.opens = sim::module::Opens::Locked;
            obj.lock = Some(sim::module::Lock {
                lockable: true,
                open_dc: 20,
                close_dc: 0,
                key: String::new(),
                key_required: false,
                auto_remove_key: false,
                rated: None,
            });
            obj.hit_points = Some((15, 15));
            obj.toughness.hardness = 0;
            obj.toughness.plot = false;
            obj.use_points = vec![[-1.2, 0.0, 0.0], [1.2, 0.0, 0.0]];
            obj.position
        }
        _ => panic!("proving ground placement 0 should be an owned door"),
    };
    // Place the player right in front of the door's use point.
    data.entry = sim::module::Spot {
        position: [door_pos[0] - 1.5, door_pos[1], door_pos[2]],
        yaw: 0.0,
    };
    let level = ground
        .with_module(data)
        .with_combat_modes(classic_registry());
    let config = sim::WorldConfig {
        sheet: sim::combat::sheet::Sheet::dev_jedi(),
        ..sim::WorldConfig::one_seat()
    };
    let mut world = SimWorld::new(config, level).expect("proving ground world");
    let last = world.snapshot();
    let mut run = Run {
        world,
        tick: 0,
        last,
    };
    let (party, _) = sides(&run.last);
    let leader = party[0];
    let door_id = run
        .last
        .entities
        .iter()
        .find(|e| e.object.is_some() && e.fighter.is_none())
        .expect("proving ground door entity")
        .id;

    run.act(switch(true));
    run.idle(1);
    assert!(
        run.last.paused_by.is_none(),
        "a locked door must never trigger Enemy Sighted autopause"
    );

    // Pause, queue Bash on the locked door: must queue immediately without advancing time.
    run.act(Action::Break);
    let paused_at = run.last.time_ms;
    assert!(run.last.paused_by.is_some());
    run.act(mod_action(QUEUE_PUSH, attack(door_id.0, None)));
    assert_eq!(
        run.last.time_ms, paused_at,
        "paused queue push takes no time"
    );
    let row = run.row(leader).expect("leader state while paused");
    assert_eq!(
        queue(&row),
        vec![(1, door_id.0)],
        "bash queued while paused"
    );
    assert_eq!(target(&row), door_id.0, "door targeted while paused");

    // Unpause and step until the door breaks open (at most 10 s of game time).
    run.act(Action::Resume);
    let mut saw_exchange = false;
    let mut autopauses = 0usize;
    let mut broken = false;
    for _ in 0..400 {
        if run.last.paused_by.is_some() {
            autopauses += 1;
            run.act(Action::Resume);
        } else {
            run.idle(1);
        }
        if run
            .last
            .combat_exchanges
            .iter()
            .any(|ex| ex.attacker == leader && ex.defender == Some(door_id))
        {
            saw_exchange = true;
        }
        let door = run.last.get(door_id).expect("door entity");
        let obj = door.object.expect("door object state");
        if obj.state != 0 {
            broken = true;
            break;
        }
    }
    assert!(saw_exchange, "bashed door must emit a CombatExchange");
    assert!(broken, "bashed locked door must break and swing open");
    assert_eq!(
        autopauses, 0,
        "bashing/breaking a locked door must not trigger Enemy Sighted or Target Defeated autopause"
    );

    // After breaking open, the next round clears target and queue cleanly.
    run.idle(80);
    let row_after = run.row(leader).expect("leader state after break");
    assert!(
        queue(&row_after).is_empty(),
        "queue cleared once door opens"
    );
    assert_eq!(
        target(&row_after),
        mod_abi::NO_ID,
        "target cleared once door opens"
    );
}
