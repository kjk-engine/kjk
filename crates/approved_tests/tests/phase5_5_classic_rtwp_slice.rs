//! PR 5.5: the mod `kjk.kotor.classic_rtwp`, classic KOTOR combat with real
//! time and pause, as a playable vertical slice that can be switched on and
//! off in the middle of a fight.
//!
//! The tests build the mod's two WASM modules from `mods/kotor-classic-rtwp`
//! and load the mod the way a profile loads it. Where the Rust target
//! `wasm32-unknown-unknown` is missing, they pass without running
//! (`approved_tests::build_wasm`).

#![cfg(all(feature = "wasm", feature = "script-mods"))]

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use fmt_odyssey::gui::{Control, Gui};
use mod_abi::view::{
    ViewEntity, ViewFrameInfo, ViewPointerState, ViewScreenPoint, ViewUiEvent, WorldPickResult,
    cursor_icon, cursor_mode, entity_flags, frame_flags, pick_flags, pick_kind, pick_object_kind,
    pointer_buttons, pointer_flags, screen_flags, ui_event_kind,
};
use record::pkg::{Compression, KjkmArchive, ModSource};
use record::{
    ActionPausePolicy, AnimDriver, ModInputKind, ModManifest, PresentationSection, SolvedMod,
};
use script_ncs::vm::ObjectId;
use session::mod_hooks;
use sim::action::Action;
use sim::combat::Outcome;
use sim::hooks::ModHooks;
use sim::script::actions::{Action as ScriptAction, Queued};
use sim::{Level, Seat, SimId, SimWorld, Snapshot, StepReason, TickInput, TickRate, step};
use ui::bus::BusValue;
use ui::screens::hud;
use ui::vm::ViewModel;
use wasm_host::{
    CompiledView, Host, ViewBusValue, ViewFrameInput, ViewFrameOutput, ViewGuest, ViewGuestConfig,
    ViewStepResult, validate_view,
};

const MOD_ID: &str = "kjk.kotor.classic_rtwp";

/// The mod's files besides its two modules.
const MOD_FILES: [&str; 6] = [
    "mod.toml",
    "rules/rtwp.toml",
    "text/strings.toml",
    "ui/mipc28x6.toml",
    "ui/tokens.json",
    "scripts/rtwp_events.rhai",
];
const SIM_MODULE: &str = "kotor_classic_rtwp.wasm";
const VIEW_MODULE: &str = "kotor_classic_rtwp_view.wasm";

/// The world's component tables of the mod, in the order `mod.toml`
/// declares them.
const COMP_ACTOR: usize = 0;
const COMP_HUD: usize = 1;

/// The input tags of `mod.toml`.
const QUEUE_PUSH: u16 = 1;
const QUEUE_CANCEL: u16 = 2;
const TOGGLE_PAUSE: u16 = 6;

/// The `rtwp_actor` flag of a round that runs the front action of the
/// character's NWScript queue.
const FROM_SCRIPT: u32 = 1 << 5;

/// The mod folder with both modules built and copied beside `mod.toml`,
/// once per test binary.
fn built() -> Option<&'static Path> {
    static BUILT: OnceLock<Option<PathBuf>> = OnceLock::new();
    BUILT
        .get_or_init(|| {
            let source = approved_tests::workspace().join("mods/kotor-classic-rtwp");
            let scratch = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("classic-rtwp");
            let target = scratch.join("target");
            let modules = approved_tests::build_wasm(&source.join("wasm"), &target)?;
            approved_tests::build_wasm(&source.join("view_wasm"), &target)?;
            let root = scratch.join("mod");
            let copies = MOD_FILES
                .iter()
                .map(|file| (source.join(file), root.join(file)))
                .chain(
                    [SIM_MODULE, VIEW_MODULE]
                        .iter()
                        .map(|module| (modules.join(module), root.join(module))),
                );
            for (from, to) in copies {
                std::fs::create_dir_all(to.parent().expect("a folder")).expect("mod folder");
                std::fs::copy(&from, &to).unwrap_or_else(|e| panic!("{}: {e}", from.display()));
            }
            Some(root)
        })
        .as_deref()
}

fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

fn solved(root: &Path) -> Vec<SolvedMod> {
    vec![SolvedMod {
        manifest: ModManifest::from_file(&root.join("mod.toml")).expect("the manifest parses"),
        root: root.to_path_buf(),
        profile_index: None,
    }]
}

/// The mod's hooks, components, inputs and settings, as a profile with only
/// this mod builds them.
fn profile(root: &Path) -> Arc<dyn ModHooks> {
    let solved = solved(root);
    let indices = record::sim_mod_indices(&solved);
    let inputs = mod_hooks::resolve_inputs_with_indices(&solved, &indices).expect("inputs");
    let components =
        mod_hooks::resolve_components_with_indices(&solved, &indices).expect("components");
    let modules = mod_hooks::wasm_mods_with_indices(&solved, &indices).expect("modules");
    let kv = mod_hooks::resolve_kv_specs(&solved, &indices).expect("kv");
    let mut book = rules::RuleBook::defaults();
    book.apply_mod_toml(&read(&root.join("rules/rtwp.toml")), MOD_ID)
        .expect("the rules apply");
    let mods =
        mod_hooks::hooks_of_full(&book, &modules, &|_, _| None, [5; 32], &inputs, &components)
            .expect("the modules load")
            .with_state_metadata(kv, Vec::new())
            .with_mod_settings(mod_hooks::resolve_settings_with_indices(&solved, &indices));
    Arc::new(mods)
}

/// A world that steps on the authority at the default tick rate.
struct Run {
    world: SimWorld,
    tick: u64,
    last: Snapshot,
}

impl Run {
    /// The crowd fight of `sim::timing::crowd`: 4 players who cannot die
    /// and 2 hostile Jedi, with the mod loaded when `mods` is given.
    fn crowd(level: &Level, start: &Snapshot, mods: Option<Arc<dyn ModHooks>>) -> Run {
        let world = SimWorld::from_snapshot(start, level.clone().with_mods(mods)).expect("world");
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

/// The `rtwp_actor` fields the tests read (`mods/kotor-classic-rtwp/wasm/src/state.rs`).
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

/// The manifest declares the switchable combat mode, its 10 zero-time
/// inputs, its two components and its 6 settings. The mod packs into a
/// `.kjkmod` and reads back the same. Its rules, its HUD layer and its Rhai
/// script load. While the mode is off, the loaded mod changes nothing in
/// the simulation: a crowd fight with the mod runs exactly as without it.
#[test]
fn manifest_package_and_no_change_while_off() {
    let Some(root) = built() else {
        return;
    };
    let manifest = ModManifest::from_file(&root.join("mod.toml")).expect("manifest");
    assert_eq!(manifest.id, MOD_ID);
    assert_eq!(
        manifest.presentation,
        Some(PresentationSection {
            anim_driver: AnimDriver::OdysseyNative,
        })
    );
    let solved = solved(root);
    let indices = record::sim_mod_indices(&solved);
    let modes = mod_hooks::resolve_sim_modes(&solved, &indices).expect("sim modes");
    assert_eq!(modes.len(), 1);
    let mode = modes[0];
    assert!(mode.switchable && mode.combat_action() && mode.combat_ai() && mode.ground_nav);
    let action_inputs: Vec<_> = manifest
        .inputs
        .iter()
        .filter(|input| matches!(input.kind, ModInputKind::Action { .. }))
        .collect();
    assert!(action_inputs.len() >= 10, "expected >= 10 action inputs");
    for input in &action_inputs {
        assert!(
            matches!(
                input.kind,
                ModInputKind::Action {
                    pause_policy: ActionPausePolicy::RunZeroDt,
                    ..
                }
            ),
            "{}",
            input.id
        );
    }
    let settings: BTreeSet<&str> = manifest.settings.iter().map(|s| s.key.as_str()).collect();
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
    let components =
        mod_hooks::resolve_components_with_indices(&solved, &indices).expect("components");
    let names: Vec<&str> = components.iter().map(|c| c.component_id.as_str()).collect();
    assert_eq!(names, ["rtwp_actor", "rtwp_hud_sync", "rtwp_party"]);

    // The packed mod reads back the same manifest and modules.
    let files: Vec<(String, Vec<u8>)> = MOD_FILES
        .iter()
        .chain(&[SIM_MODULE, VIEW_MODULE])
        .map(|file| {
            let bytes = std::fs::read(root.join(file)).expect("a mod file");
            (file.to_string(), bytes)
        })
        .collect();
    let packed = KjkmArchive::pack_entries(&files, Compression::Deflate).expect("pack");
    let path = root.with_file_name("classic_rtwp.kjkmod");
    std::fs::write(&path, packed).expect("write the package");
    let package = ModSource::open(&path).expect("open the package");
    assert_eq!(package.manifest().expect("packed manifest"), manifest);
    for (file, bytes) in &files {
        assert_eq!(
            &package.read_file(file, 1 << 24).expect(file),
            bytes,
            "{file}"
        );
    }

    // The rules reach the module's init numbers.
    let mut book = rules::RuleBook::defaults();
    let applied = book
        .apply_mod_toml(&read(&root.join("rules/rtwp.toml")), MOD_ID)
        .expect("rules");
    assert_eq!(applied, 61);
    for (rule, value) in [
        ("round_ms", 3000.0),
        ("stagger_ms", 1500.0),
        ("enemy_sighted_pause_m", 30.0),
        ("ranged_close_m", 5.0),
        ("ranged_close_tsl_m", 5.0),
        ("sneak_range_m", 10.0),
        ("sneak_facing_deg", 45.0),
        ("dodge_cap", 10.0),
        ("bbd_reflect_margin", 6.0),
    ] {
        assert_eq!(book.mod_number(MOD_ID, rule), Some(value), "{rule}");
    }

    // The HUD layer applies to KOTOR's controls and adds the round bar,
    // the reticle and the queue count.
    let mut ui_tokens = (**ui::tokens::UiTokens::embedded()).clone();
    ui_tokens
        .apply_override_json(
            MOD_ID,
            &read(&root.join("ui/tokens.json")),
            &mut BTreeMap::new(),
            &mut Vec::new(),
        )
        .expect("the mod's tokens");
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
    let layer = root.join("ui/mipc28x6.toml");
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

    // If real K1 / TSL game installs are available, apply each game's paired
    // `ui/mipc28x6.toml` directly to its stock HUD layout and require zero errors.
    let discovery = approved_tests::discovery();
    let k1_layer = approved_tests::workspace().join("mods/kotor-classic-rtwp-k1/ui/mipc28x6.toml");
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

    script_host::ScriptModule::load(
        MOD_ID,
        &read(&root.join("scripts/rtwp_events.rhai")),
        script_host::ScriptFilter::default(),
    )
    .expect("the Rhai script loads");

    // While the mode is off, nothing differs from a game without the mod.
    let (level, start) = sim::timing::crowd(6, true, 0);
    let mut plain = Run::crowd(&level, &start, None);
    let mut modded = Run::crowd(&level, &start, Some(profile(root)));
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
    let Some(root) = built() else {
        return;
    };
    let (level, mut start) = sim::timing::crowd(7, true, 0);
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
    let mut run = Run::crowd(&level, &start, Some(profile(root)));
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
    let Some(root) = built() else {
        return;
    };
    let (level, start) = sim::timing::crowd(6, true, 0);
    let mods = profile(root);
    let mut a = Run::crowd(&level, &start, Some(Arc::clone(&mods)));
    let mut b = Run::crowd(&level, &start, Some(Arc::clone(&mods)));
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
    let mut loaded = Run::crowd(&level, &saved, Some(mods));
    for _ in 0..200 {
        let tick = a.tick + 1;
        let one = a.idle(1).hash();
        assert_eq!(loaded.idle(1).hash(), one, "tick {tick}");
    }
}

/// A hostile character whose NWScript queue holds an attack fights the
/// character that the script names, in rounds that come from its script.
#[test]
fn script_queue_drives_hostile_rounds() {
    let Some(root) = built() else {
        return;
    };
    let (level, mut start) = sim::timing::crowd(7, true, 0);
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
    let mut run = Run::crowd(&level, &start, Some(profile(root)));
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
fn view_frame(mode_on: bool, paused: bool) -> ViewFrameInput {
    let mut hud = vec![0u8; 32];
    hud[0] = 1;
    hud[1] = 1;
    hud[2] = 2;
    hud[4] = 1;
    hud[5] = 3;
    hud[20..24].copy_from_slice(&1000u32.to_le_bytes());
    hud[24..26].copy_from_slice(&3000u16.to_le_bytes());
    let hostile = 2;
    let picker = move |_: f32, _: f32, _: f32| WorldPickResult {
        hit_kind: pick_kind::ACTOR,
        entity_id: hostile,
        object_kind: pick_object_kind::CREATURE,
        flags: pick_flags::HOSTILE,
        world_pos: [3.0, 0.0, 1.0],
        ..WorldPickResult::default()
    };
    let projector = |_: [f32; 3]| {
        Some(ViewScreenPoint {
            x: 320.0,
            y: 200.0,
            nx: 0.4,
            ny: 0.33,
            depth: 3.0,
            flags: screen_flags::IN_FRONT | screen_flags::ON_SCREEN,
        })
    };
    let entity = |id: u32, side: u32| ViewEntity {
        id,
        flags: entity_flags::ALIVE | entity_flags::FIGHTER | side,
        ..ViewEntity::default()
    };
    ViewFrameInput {
        sim_tick: 10,
        info: ViewFrameInfo {
            view_ms: 2500,
            dt_secs: 0.016,
            alpha: 1.0,
            own_entity: 1,
            target_entity: hostile,
            entity_count: 2,
            flags: if paused { frame_flags::PAUSED } else { 0 },
        },
        entities: vec![
            entity(1, entity_flags::PARTY),
            entity(hostile, entity_flags::HOSTILE),
        ],
        components: BTreeMap::from([(format!("{MOD_ID}:rtwp_hud_sync"), vec![(1, hud)])]),
        notices: vec![(MOD_ID.to_string(), 0xFF03, vec![1, 0, 0xFF, 0])],
        pointer: ViewPointerState {
            cursor_x: 400.0,
            cursor_y: 300.0,
            window_w: 800.0,
            window_h: 600.0,
            scale_factor: 1.0,
            buttons_held: pointer_buttons::LEFT,
            buttons_pressed: pointer_buttons::LEFT,
            flags: pointer_flags::IN_WINDOW | pointer_flags::CURSOR_VISIBLE,
            ..ViewPointerState::default()
        },
        ui_events_by_mod: BTreeMap::from([(
            MOD_ID.to_string(),
            vec![ViewUiEvent::new(
                ui_event_kind::CLICK,
                "rtwp_queue_cancel",
                1,
            )],
        )]),
        world_picker: Some(Arc::new(picker)),
        projector: Some(Arc::new(projector)),
        mode_active_mods: if mode_on {
            BTreeSet::from([MOD_ID.to_string()])
        } else {
            BTreeSet::new()
        },
        ..ViewFrameInput::default()
    }
}

fn view_step(view: &mut ViewGuest, input: ViewFrameInput) -> ViewFrameOutput {
    match view.step(Arc::new(input)) {
        ViewStepResult::Ok(out) => out,
        ViewStepResult::Fault(fault) => panic!("the view module failed: {fault}"),
        ViewStepResult::Disabled => panic!("the view module is disabled"),
    }
}

/// The view module frees the cursor and shows the attack cursor over a
/// hostile character. A left click there queues an attack, and a click on
/// a queue slot cancels it. The module fills the queue pictures, the
/// queue count, the round bar, the reticle and the pause banner with its
/// reason. With the mode off, it asks for nothing.
#[test]
fn view_module_cursor_clicks_and_hud() {
    let Some(root) = built() else {
        return;
    };
    let bytes = std::fs::read(root.join(VIEW_MODULE)).expect("the view module");
    let host = Host::with_cache(None).expect("wasm host");
    let validated = validate_view(MOD_ID, &bytes).expect("a valid view module");
    let compiled = CompiledView::compile(&host, &validated).expect("compiled");
    let mut view = ViewGuest::new(
        compiled,
        ViewGuestConfig {
            mod_id: MOD_ID.into(),
            components: vec![format!("{MOD_ID}:rtwp_hud_sync")],
            targets: vec![MOD_ID.into()],
            notices: vec![MOD_ID.into()],
            ..ViewGuestConfig::default()
        },
    )
    .expect("the view guest starts");

    let out = view_step(&mut view, view_frame(true, true));
    let cursor = out.cursor.as_ref().expect("a cursor request");
    assert_eq!(cursor.mode, cursor_mode::FREE_RMB_ORBIT);
    assert_eq!(cursor.icon.as_deref(), Some(cursor_icon::ATTACK));
    let icon = |name: &str| ViewBusValue::Icon(Some(name.to_string()));
    let text = |value: &str| ViewBusValue::Text(value.to_string());
    let expected = [
        ("queue0", icon("i_attack")),
        ("queue1", icon(cursor_icon::USE)),
        ("queue2", ViewBusValue::Icon(None)),
        ("queue_count", text("2")),
        ("round", ViewBusValue::Ratio(1500.0, 3000.0)),
        ("in_combat", ViewBusValue::Bool(true)),
        ("banner", text("PAUSED: Enemy Sighted")),
        ("reticle_icon", icon("hostilereticle")),
        (
            "reticle",
            ViewBusValue::Vec2 {
                x: 320.0,
                y: 200.0,
                visible: true,
            },
        ),
    ];
    for (key, value) in &expected {
        assert_eq!(out.bus_writes.get(*key), Some(value), "{key}");
    }
    let sent: Vec<(&str, &[u8])> = out
        .actions
        .iter()
        .map(|call| {
            assert_eq!(call.target_mod_id, MOD_ID);
            (call.input_id.as_str(), call.payload.as_slice())
        })
        .collect();
    let push = attack(2, None);
    assert_eq!(
        sent,
        [
            ("queue_cancel", &[1u8][..]),
            ("queue_push", push.as_slice())
        ]
    );

    let mut resumed_in = view_frame(true, false);
    resumed_in.sim_tick = 11;
    let resumed = view_step(&mut view, resumed_in);
    // The leader still has orders queued, so the banner goes from the pause
    // to KOTOR's combat mode message (K1's string 48208) and stays up.
    assert_eq!(
        resumed.bus_writes.get("banner"),
        Some(&text("Combat mode engaged."))
    );
    assert_eq!(
        resumed.bus_writes.get("banner_strref"),
        Some(&wasm_host::view::ViewBusValue::Int(48208))
    );

    // Left-clicking empty ground never triggers point-and-click movement in
    // Classic KOTOR (original KOTOR moves with keyboard / LMB+RMB, never ground clicks).
    let ground_frame = |sim_tick: u64, click_to_move: bool| {
        let mut frame = view_frame(true, false);
        frame.sim_tick = sim_tick;
        frame.ui_events_by_mod.clear();
        if click_to_move {
            frame.info.flags |= frame_flags::CLICK_TO_MOVE;
        }
        frame.world_picker = Some(Arc::new(|_: f32, _: f32, _: f32| WorldPickResult {
            hit_kind: pick_kind::GROUND,
            entity_id: mod_abi::NO_ID,
            walkable: 1,
            world_pos: [4.5, -2.0, 0.0],
            ..WorldPickResult::default()
        }));
        frame
    };
    for (tick, flag) in [(12, false), (13, true)] {
        let out = view_step(&mut view, ground_frame(tick, flag));
        assert!(
            out.actions.is_empty(),
            "empty ground click must not emit click_move (click_to_move={flag})"
        );
    }

    // A slightly ahead `round_start` clamps round progress to 0 rather than
    // wrapping to 100%.
    let mut ahead = view_frame(true, false);
    ahead.sim_tick = 14;
    ahead.info.view_ms = 900;
    let ahead_out = view_step(&mut view, ahead);
    assert_eq!(
        ahead_out.bus_writes.get("round"),
        Some(&ViewBusValue::Ratio(0.0, 3000.0))
    );

    let mut off_in = view_frame(false, false);
    off_in.sim_tick = 15;
    let off = view_step(&mut view, off_in);
    assert!(off.cursor.is_none());
    assert!(off.actions.is_empty());
    assert!(off.bus_writes.is_empty());
}

/// Engine `Action::Break` / `Action::Resume` pause and resume cleanly in
/// Classic mode, and retired mod tag 6 (`toggle_pause`) is ignored both when
/// the mode is off and when it is on.
#[test]
fn engine_pause_and_retired_toggle_pause_tag() {
    let Some(root) = built() else {
        return;
    };
    let (level, start) = sim::timing::crowd(6, true, 0);
    let mut run = Run::crowd(&level, &start, Some(profile(root)));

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
    let Some(root) = built() else {
        return;
    };
    let (level, start) = sim::timing::crowd(6, true, 0);
    let mut run = Run::crowd(&level, &start, Some(profile(root)));
    let fighting = loop {
        let snapshot = run.idle(1).clone();
        if blows_since(&snapshot, start.tick) > 0 {
            break snapshot;
        }
        assert!(run.tick < start.tick + 4000, "the crowd never fought");
    };

    let switched = run.act(switch(true)).clone();
    assert_eq!(switched.active_sim_modes, vec![0]);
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
    let Some(root) = built() else {
        return;
    };
    let (mut run, player, hostiles) = approach_run(root, &[[6.0, -10.0, 0.0]]);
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
    let Some(root) = built() else {
        return;
    };
    let soldiers = [[6.0, -10.0, 0.0], [7.0, -8.0, 0.0], [7.0, -12.0, 0.0]];
    let (mut run, player, hostiles) = approach_run(root, &soldiers);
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
fn approach_run(root: &Path, soldiers: &[[f32; 3]]) -> (Run, SimId, Vec<SimId>) {
    use sim::combat::sheet::{Sheet, factions};
    use sim::module::{ObjectData, Placement, Repute, Spot};

    let ground = sim::determinism::proving_ground();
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
    let level = Level::arena()
        .with_module(data)
        .with_mods(Some(profile(root)));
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
    let Some(root) = built() else {
        return;
    };
    let ground = sim::determinism::proving_ground();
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
    let level = ground.with_module(data).with_mods(Some(profile(root)));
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
