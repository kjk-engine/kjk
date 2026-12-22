//! PR 5.3: View ABI v3, UI Data Bus v2, KOTOR's own HUD controls while a
//! mod's combat mode is on, the camera rig, the mouse cursor's owners, the
//! Options page's combat rows, and switching combat modes during play.
//!
//! These tests need no game data and no features.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use fmt_odyssey::gui::{Control, Gui};
use mod_abi::view::{
    MAX_BUS_KEYS_PER_MOD, MAX_CAMERA_RIG_RADIUS_M, MAX_CURSOR_ICON_BYTES, MAX_UI_EVENT_ID_BYTES,
    PickCandidate, VIEW_ABI_VERSION_V2, VIEW_ABI_VERSION_V3, ViewFrameInfo, ViewUiEvent,
    cursor_icon, cursor_mode, frame_flags, imports, min_view_abi_for_import, pick_kind,
    pick_object_kind, screen_flags, view_abi_supported,
};
use session::combat_mode::{
    StealthToggleLatch, apply_ui_mod_settings, decode_mod_combat_log_notice,
    decode_mod_floating_feedback_notice, format_mod_combat_log, format_mod_floating_feedback,
    set_mode_actions, switch_mode_actions,
};
use session::view_rig::{
    CameraRig, ClassicControlsInput, ControlsPreset, CursorContext, CursorOwner, GroundHit,
    PickTarget, RigInput, ViewCamera, apply_rig_camera, crosshair_hidden, cursor_owner,
    cycle_hostile_target, mod_cursor_free, pick_world, resolve_controls, rmb_orbits, within_radius,
};
use sim::action::Action;
use sim::hooks::{
    HookKey, Hooks, MOD_NOTICE_TAG_COMBAT_LOG, MOD_NOTICE_TAG_FLOATING_FEEDBACK, NO_ID,
    SimCmdEmitCombatLog, SimCmdEmitFloatingFeedback, SimModeSpec, SimSettingValue, ValidatedSimCmd,
    combat_log_category, feedback_kind,
};
use ui::bus::{
    BusValue, HudAction, MAX_MOD_BUS_KEYS, MODE_ACTIVE_KEY, UiAction, UiDataBus, UiEventKind,
    mode_active_key, parse_ui_action,
};
use ui::layout_files;
use ui::paint::ControlState;
use ui::screens::combat_options::{
    CLICK_TO_MOVE_KEY, COMBAT_MODE_KEY, CONTROLS_PRESET_KEY, CombatChoice, CombatOptions,
    click_to_move, combat_choice, combat_choice_settings, combat_choices, controls_preset,
    mod_setting_key,
};
use ui::screens::hud;
use ui::tokens::UiTokens;
use ui::vm::{CombatModeView, ModSettingKind, ModSettingView, ModSettingsView, ViewModel};

/// Builds a one-layout GUI from layout TOML, or the parse error.
fn layout(toml: &str) -> Result<Gui, String> {
    let tokens = UiTokens::embedded().as_layout_tokens();
    let file = layout_files::parse("phase5_3.toml", toml, &tokens).map_err(|e| format!("{e:?}"))?;
    let mut no_parts = |_name: &str| Err::<Gui, String>("no parts".into());
    layout_files::standalone_gui("phase5_3.toml", &file, &tokens, &mut no_parts)
        .map_err(|e| format!("{e:?}"))
}

/// A layout of one button that sets `field` to the TOML value `value`.
fn one_button(field: &str, value: &str) -> Result<Gui, String> {
    layout(&format!(
        "layout = \"phase5_3\"\nframe = [640, 480]\n[[control]]\ntag = \"BTN\"\nkind = \"button\"\nleft = 0\ntop = 0\nwidth = 40\nheight = 20\n{field} = {value}\n"
    ))
}

/// A view model whose bus says that `active` modes, of the `known` ones,
/// are on. The first active mode provides KOTOR's HUD and controls, as the
/// Classic mode does.
fn vm_with_modes(known: &[&str], active: &[&str]) -> ViewModel {
    let mut vm = ViewModel::default();
    vm.bus
        .populate_modes(known.iter().copied(), active.iter().copied());
    vm.bus
        .populate_mode_parts(active.first().copied(), !active.is_empty());
    vm
}

/// The ABI version range the host accepts, and the version each hostcall
/// needs.
#[test]
fn view_abi_v3_versions_and_imports() {
    approved_tests::init_stage_plugins();
    assert_eq!(VIEW_ABI_VERSION_V3, 3);
    for (version, supported) in [(0, false), (1, true), (2, true), (3, true)] {
        assert_eq!(view_abi_supported(version), supported, "version {version}");
    }
    let cases = [
        (imports::V3.as_slice(), Some(VIEW_ABI_VERSION_V3)),
        (imports::V2.as_slice(), Some(VIEW_ABI_VERSION_V2)),
        (&[imports::READ_FRAME_INFO], Some(1)),
        (&["no_such_hostcall"], None),
    ];
    for (names, wanted) in cases {
        for name in names {
            assert_eq!(min_view_abi_for_import(name), wanted, "import {name}");
        }
    }
    assert_eq!(
        imports::V3,
        [
            "set_cursor_mode",
            "read_pointer_state",
            "read_ui_events",
            "pick_world_at_cursor",
            "project_world_to_screen",
            "bus_set_icon",
            "bus_set_pos",
        ]
    );

    // The cursor pictures are KOTOR's own, and each fits the name limit.
    for name in cursor_icon::ALL {
        assert!(cursor_icon::is_known(name), "{name}");
        assert!(name.len() <= MAX_CURSOR_ICON_BYTES, "{name}");
    }
    assert!(!cursor_icon::is_known("gui_mp_madeup"));

    // A UI event keeps its input id, cut at the limit.
    let long = "x".repeat(MAX_UI_EVENT_ID_BYTES + 8);
    for (id, kept) in [
        ("attack", "attack"),
        (long.as_str(), &long[..MAX_UI_EVENT_ID_BYTES]),
    ] {
        let event = ViewUiEvent::new(mod_abi::view::ui_event_kind::RIGHT_CLICK, id, -3);
        assert_eq!((event.input_id(), event.arg), (kept, -3));
    }
}

/// The MODE_ACTIVE and MINIGAME frame flags, and when the camera rig may
/// move. A pause does not stop it.
#[test]
fn frame_flags_mode_active_and_rig_block() {
    approved_tests::init_stage_plugins();
    use frame_flags::*;
    // (flags, mode active, minigame, rig blocked)
    let cases = [
        (MODE_ACTIVE, true, false, false),
        (MODE_ACTIVE | PAUSED, true, false, false),
        (0, false, false, true),
        (PAUSED, false, false, true),
        (MODE_ACTIVE | TALKING, true, false, true),
        (MODE_ACTIVE | CAMERA_TAKEN, true, false, true),
        (MODE_ACTIVE | UI_OPEN, true, false, true),
        (MODE_ACTIVE | MINIGAME, true, true, true),
    ];
    for (flags, mode, minigame, blocked) in cases {
        let info = ViewFrameInfo {
            flags,
            ..ViewFrameInfo::default()
        };
        assert_eq!(
            (
                info.is_mode_active(),
                info.is_minigame(),
                info.is_camera_rig_blocked()
            ),
            (mode, minigame, blocked),
            "flags {flags:#b}"
        );
    }
}

/// A mod may hold 256 bus keys. Icon and position values are cleaned when
/// they are set.
#[test]
fn bus_v2_key_cap_and_value_cleaning() {
    approved_tests::init_stage_plugins();
    assert_eq!(MAX_MOD_BUS_KEYS, 256);
    assert_eq!(MAX_BUS_KEYS_PER_MOD, MAX_MOD_BUS_KEYS);
    let mut bus = UiDataBus::default();
    for n in 0..MAX_MOD_BUS_KEYS {
        assert!(bus.set_mod("big-hud", &format!("k{n}"), BusValue::Int(n as i64)));
    }
    assert!(!bus.set_mod("big-hud", "one_more", BusValue::Int(0)));
    assert!(
        bus.set_mod("big-hud", "k0", BusValue::Int(9)),
        "an existing key still updates"
    );

    let cases = [
        (
            BusValue::Icon(Some("gui_mp_attacku_and_more".into())),
            BusValue::Icon(Some("gui_mp_attacku_a".into())),
        ),
        (BusValue::Icon(Some(String::new())), BusValue::Icon(None)),
        (
            BusValue::Vec2 {
                x: f32::NAN,
                y: 3.0,
                visible: true,
            },
            BusValue::Vec2 {
                x: 0.0,
                y: 3.0,
                visible: false,
            },
        ),
        (
            BusValue::Vec2 {
                x: 1.0,
                y: 2.0,
                visible: true,
            },
            BusValue::Vec2 {
                x: 1.0,
                y: 2.0,
                visible: true,
            },
        ),
    ];
    let mut bus = UiDataBus::default();
    for (set, kept) in cases {
        assert!(bus.set_mod("hud", "value", set.clone()));
        assert_eq!(bus.get("mod:hud:value"), Some(&kept), "{set:?}");
    }
}

/// `bind_icon` fills a control's picture, `bind_pos` hides it or moves it
/// to a window position, and the moved control stays inside the frame.
#[test]
fn bus_v2_icon_and_position_bindings() {
    approved_tests::init_stage_plugins();
    let gui = layout(
        r#"
layout = "phase5_3"
frame = [640, 480]

[[control]]
tag = "LBL_ICON"
kind = "label"
left = 0
top = 0
width = 32
height = 32
bind_icon = "mod:hud:icon"

[[control]]
tag = "LBL_MARK"
kind = "label"
left = 0
top = 40
width = 40
height = 20
bind_pos = "mod:hud:mark"
"#,
    )
    .expect("layout parses");
    let icon = gui.find("LBL_ICON").unwrap();
    let mark = gui.find("LBL_MARK").unwrap();
    let mut bus = UiDataBus::default();
    assert!(
        bus.positioned(&gui, |at| at).is_none(),
        "no position on the bus"
    );

    bus.set_mod("hud", "icon", BusValue::Icon(Some("gui_mp_talku".into())));
    let mut state = ControlState::default();
    bus.apply_bindings(icon, &mut state);
    assert_eq!(state.fill.as_deref(), Some("gui_mp_talku"));

    // (bus position, whether the control shows, where its top left lands)
    let cases = [
        ((100.0, 200.0, true), false, (80, 190)),
        ((100.0, 200.0, false), true, (80, 190)),
        ((-50.0, 1000.0, true), false, (0, 460)),
        ((630.0, 5.0, true), false, (600, 0)),
    ];
    for ((x, y, visible), hidden, (left, top)) in cases {
        bus.set_mod("hud", "mark", BusValue::Vec2 { x, y, visible });
        let mut state = ControlState::default();
        bus.apply_bindings(mark, &mut state);
        assert_eq!(state.hidden, hidden, "({x}, {y}, {visible})");
        let moved = bus.positioned(&gui, |at| at).expect("a control moves");
        let extent = &moved.find("LBL_MARK").unwrap().extent;
        assert_eq!((extent.left, extent.top), (left, top), "({x}, {y})");
        assert_eq!(moved.find("LBL_ICON").unwrap().extent, icon.extent);
    }
}

/// The right click and wheel events of a layout, the `view:` and `@hud:`
/// event specs, and which event each pointer action reads.
#[test]
fn layout_events_and_actions() {
    approved_tests::init_stage_plugins();
    // (field, spec, canonical form or None when the layout is refused)
    let cases = [
        ("on_right_click", "view:Attack:2", Some("view:attack:2")),
        ("on_wheel_up", "view:zoom:-1", Some("view:zoom:-1")),
        ("on_wheel_down", "@hud:lead:2", Some("@hud:lead:2")),
        (
            "on_press",
            "@hud:open:inventory",
            Some("@hud:open:inventory"),
        ),
        ("on_press", "@hud:swap_weapons", Some("@hud:swap_weapons")),
        ("on_press", "@hud:lead:3", None),
        ("on_right_click", "view:attack:two", None),
        ("on_wheel_up", "view:bad id:1", None),
        ("on_wheel_down", "@hud:dance", None),
    ];
    for (field, spec, canonical) in cases {
        let parsed = one_button(field, &format!("\"{spec}\""));
        match canonical {
            Some(canonical) => {
                let gui = parsed.unwrap_or_else(|e| panic!("{field} = {spec}: {e}"));
                let own = &gui.find("BTN").unwrap().own;
                let kind = match field {
                    "on_press" => UiEventKind::Click,
                    "on_right_click" => UiEventKind::RightClick,
                    "on_wheel_up" => UiEventKind::WheelUp,
                    _ => UiEventKind::WheelDown,
                };
                assert_eq!(kind.spec(own), Some(canonical), "{field}");
                let others = [
                    UiEventKind::Click,
                    UiEventKind::RightClick,
                    UiEventKind::WheelUp,
                    UiEventKind::WheelDown,
                ];
                for other in others.into_iter().filter(|other| *other != kind) {
                    assert_eq!(other.spec(own), None, "{field} answers only {kind:?}");
                }
            }
            None => assert!(parsed.is_err(), "{field} = {spec} must be refused"),
        }
    }

    let actions = [
        (
            "view:attack:2",
            UiAction::View {
                input_id: "attack".into(),
                arg: 2,
            },
        ),
        ("@hud:pause", UiAction::Hud(HudAction::Pause)),
        ("@hud:solo", UiAction::Hud(HudAction::Solo)),
        ("@hud:stealth", UiAction::Hud(HudAction::Stealth)),
        ("@hud:minimap", UiAction::Hud(HudAction::Minimap)),
        ("@hud:swap_weapons", UiAction::Hud(HudAction::SwapWeapons)),
        ("@hud:lead:1", UiAction::Hud(HudAction::Lead(1))),
        (
            "@hud:open:map",
            UiAction::Hud(HudAction::Open("map".into())),
        ),
    ];
    for (spec, action) in actions {
        assert_eq!(parse_ui_action(spec), Some(action), "{spec}");
    }
}

/// KOTOR's own combat controls on the `mipc28x6` HUD show while a mod's
/// combat mode is on and hide otherwise, as they always have.
#[test]
fn mipc28x6_controls_unhide_in_combat_mode() {
    approved_tests::init_stage_plugins();
    assert_eq!(hud::LAYOUT, "mipc28x6");
    let off = vm_with_modes(&["kotor"], &[]);
    let mut on = vm_with_modes(&["kotor"], &["kotor"]);
    on.hud = Some(ui::vm::HudView {
        can_stealth: true,
        ..Default::default()
    });
    let mut paused = on.clone();
    paused.bus.populate_core(None, None, false, true);
    assert!(!hud::classic(&off) && hud::classic(&on));

    // When the leader cannot stealth, `TB_STEALTH` stays hidden even in Classic mode.
    let mut no_stealth = vm_with_modes(&["kotor"], &["kotor"]);
    no_stealth.hud = Some(ui::vm::HudView::default());
    let tb_stealth_ctrl = Control {
        tag: "TB_STEALTH".into(),
        ..Control::default()
    };
    assert!(
        hud::state(&tb_stealth_ctrl, &no_stealth).hidden,
        "TB_STEALTH must be hidden in Classic mode when leader cannot stealth"
    );

    // The mode that provides KOTOR's HUD says when its party is in combat.
    let mut combat = on.clone();
    combat
        .bus
        .set_mod("kotor", "in_combat", BusValue::Bool(true));

    // (tag, unhide, hidden with no mode, hidden in a mode out of combat,
    // hidden in a mode while paused out of combat, hidden in combat)
    let cases = [
        ("TB_PAUSE", false, true, false, false, false),
        ("TB_STEALTH", false, true, false, false, false),
        ("TB_SOLO", false, true, false, false, false),
        ("BTN_CLEARALL", false, true, true, true, false),
        ("BTN_CLEARONE", false, true, true, true, false),
        ("BTN_ACTIONUP0", false, true, false, false, false),
        ("BTN_ACTIONDOWN0", false, true, false, false, false),
        ("LBL_QUEUE0", false, true, true, true, false),
        ("LBL_COMBATBG1", false, true, true, true, false),
        ("LBL_CMBTEFCTRED1", false, true, true, true, true),
        ("LBL_CMBTEFCTINC1", false, true, true, true, true),
        (hud::SWAP, false, true, false, false, false),
        ("LBL_PAUSED", false, false, true, false, true),
        ("LBL_CMBTMODEMSG", false, true, true, false, true),
        ("LBL_MAP", false, true, true, true, true),
        ("LBL_MAP", true, false, false, false, false),
    ];
    for (tag, unhide, no_mode, mode, mode_paused, mode_combat) in cases {
        let mut control = Control {
            tag: tag.into(),
            ..Control::default()
        };
        control.own.unhide = unhide;
        let hidden = |vm: &ViewModel| hud::state(&control, vm).hidden;
        assert_eq!(
            (hidden(&off), hidden(&on), hidden(&paused), hidden(&combat)),
            (no_mode, mode, mode_paused, mode_combat),
            "{tag} (unhide {unhide})"
        );
    }
}

/// `when_mode_active` shows a control only while any mode, or one named
/// mode, is on.
#[test]
fn when_mode_active_condition() {
    approved_tests::init_stage_plugins();
    // (TOML value, the field as parsed, or None when the layout is refused)
    let parses = [
        ("true", Some(Some(""))),
        ("false", Some(None)),
        ("\"Kotor\"", Some(Some("kotor"))),
        ("\"not a mod\"", None),
        ("3", None),
    ];
    for (value, wanted) in parses {
        let parsed = one_button("when_mode_active", value);
        match wanted {
            Some(field) => {
                let gui = parsed.unwrap_or_else(|e| panic!("when_mode_active = {value}: {e}"));
                let own = &gui.find("BTN").unwrap().own;
                assert_eq!(own.when_mode_active.as_deref(), field, "{value}");
            }
            None => assert!(
                parsed.is_err(),
                "when_mode_active = {value} must be refused"
            ),
        }
    }

    // (condition, active modes, shown)
    let cases = [
        (None, &[][..], true),
        (Some(""), &[][..], false),
        (Some(""), &["jedi"][..], true),
        (Some("kotor"), &["jedi"][..], false),
        (Some("kotor"), &["kotor"][..], true),
    ];
    for (condition, active, shown) in cases {
        let vm = vm_with_modes(&["kotor", "jedi"], active);
        let mut control = Control::default();
        control.own.when_mode_active = condition.map(str::to_string);
        assert_eq!(
            vm.bus.mode_condition(&control),
            shown,
            "{condition:?} {active:?}"
        );
        let mut state = ControlState::default();
        vm.bus.apply_bindings(&control, &mut state);
        assert_eq!(state.hidden, !shown, "{condition:?} {active:?}");
    }
    let vm = vm_with_modes(&["kotor", "jedi"], &["jedi"]);
    let flag = |key: &str| vm.bus.get(key).cloned();
    assert_eq!(flag(MODE_ACTIVE_KEY), Some(BusValue::Bool(true)));
    assert_eq!(flag(&mode_active_key("Jedi")), Some(BusValue::Bool(true)));
    assert_eq!(flag(&mode_active_key("kotor")), Some(BusValue::Bool(false)));

    // Patched existing vanilla controls (e.g. `BTN_ACTION0..3`, `LBL_ACTION0..3`,
    // `BTN_TARGET0..2`, `TB_SOLO`, `TB_STEALTH`) keep their base visibility and
    // ignore inactive mod bindings, `unhide`, and events when `when_mode_active`
    // is false; classic-only controls stay hidden by `hud::state`, and mod-added
    // controls hide via `apply_bindings`.
    let mut base = layout(
        r#"
layout = "mipc28x6"
frame = [800, 600]

[[control]]
tag = "BTN_ACTION0"
kind = "button"
left = 10
top = 10
width = 40
height = 40

[[control]]
tag = "LBL_ACTION0"
kind = "label"
left = 10
top = 10
width = 40
height = 40

[[control]]
tag = "LBL_QUEUE0"
kind = "label"
left = 60
top = 10
width = 40
height = 40

[[control]]
tag = "TB_SOLO"
kind = "button"
left = 100
top = 10
width = 40
height = 40

[[control]]
tag = "TB_STEALTH"
kind = "button"
left = 140
top = 10
width = 40
height = 40
"#,
    )
    .expect("base layout");
    let patch = r#"
override = "mipc28x6"

[[control]]
tag = "BTN_ACTION0"
on_press = "view:rtwp_action_slot:0"
when_mode_active = "kotor"

[[control]]
tag = "LBL_ACTION0"
bind_icon = "mod:kotor:slot0"
when_mode_active = "kotor"

[[control]]
tag = "LBL_QUEUE0"
unhide = true
when_mode_active = "kotor"

[[control]]
tag = "TB_SOLO"
on_press = "@hud:solo"
unhide = true
when_mode_active = "kotor"

[[control]]
tag = "TB_STEALTH"
on_press = "@hud:stealth"
unhide = true
when_mode_active = "kotor"

[[control]]
tag = "LBL_MOD_ADDED"
kind = "label"
left = 120
top = 10
width = 40
height = 40
when_mode_active = "kotor"
"#;
    let tokens = UiTokens::embedded().as_layout_tokens();
    let file = layout_files::parse("test.toml", patch, &tokens).expect("parse override");
    let mut no_parts = |_name: &str| Err::<Gui, String>("no parts".into());
    layout_files::apply_override(
        &mut base,
        "mipc28x6",
        "test.toml",
        &file,
        &tokens,
        &mut no_parts,
    )
    .expect("apply override");
    let mut off_vm = vm_with_modes(&["kotor"], &[]);
    off_vm
        .bus
        .set_mod("kotor", "slot0", BusValue::Icon(Some("i_medpac".into())));

    let mut btn_state = ControlState::default();
    off_vm
        .bus
        .apply_bindings(base.find("BTN_ACTION0").unwrap(), &mut btn_state);
    assert!(
        !btn_state.hidden,
        "shared vanilla action bar button stays visible when mode is off"
    );
    let mut lbl_state = ControlState::default();
    off_vm
        .bus
        .apply_bindings(base.find("LBL_ACTION0").unwrap(), &mut lbl_state);
    assert!(
        !lbl_state.hidden && lbl_state.fill.is_none(),
        "shared vanilla action bar icon stays visible without inactive mod bind_icon"
    );
    let queue_ctrl = base.find("LBL_QUEUE0").unwrap();
    let mut queue_state = hud::state(queue_ctrl, &off_vm);
    off_vm.bus.apply_bindings(queue_ctrl, &mut queue_state);
    assert!(
        queue_state.hidden,
        "unhidden classic-only control hides when mode is off"
    );
    let mut off_active_vm = off_vm.clone();
    off_active_vm.hud = Some(ui::vm::HudView {
        solo: true,
        stealth: true,
        ..Default::default()
    });
    for tag in ["TB_SOLO", "TB_STEALTH"] {
        let ctrl = base.find(tag).unwrap();
        let mut idle = hud::state(ctrl, &off_vm);
        off_vm.bus.apply_bindings(ctrl, &mut idle);
        assert!(
            idle.hidden,
            "{tag} stays hidden in JA mode when inactive even if a mod sets unhide + when_mode_active"
        );
        let mut active = hud::state(ctrl, &off_active_vm);
        off_active_vm.bus.apply_bindings(ctrl, &mut active);
        assert!(
            !active.hidden && active.selected,
            "{tag} shows lit in JA mode when active even if a mod sets unhide + when_mode_active"
        );
    }
    let mut added_state = ControlState::default();
    off_vm
        .bus
        .apply_bindings(base.find("LBL_MOD_ADDED").unwrap(), &mut added_state);
    assert!(
        added_state.hidden,
        "mod-added control hides when mode is off"
    );
}

/// A world pick hits the nearest object a view mod may see, or the ground.
/// Objects it may not see are passed through, so a pick never shows where
/// a hidden enemy or an undiscovered mine stands.
#[test]
fn world_pick_skips_what_a_view_mod_may_not_see() {
    approved_tests::init_stage_plugins();
    let ray = ([0.0, 0.0, 1.0], [1.0, 0.0, 0.0]);
    let target = |entity_id, x: f32, candidate, object_kind| PickTarget {
        entity_id,
        candidate,
        object_kind,
        flags: 0,
        feet_m: [x, 0.0, 0.0],
        radius_m: 0.5,
        height_m: 2.0,
    };
    let actor = |hidden, hostile| PickCandidate {
        kind: pick_kind::ACTOR,
        hidden,
        hostile,
        ..PickCandidate::default()
    };
    let mine = |found_by_party| PickCandidate {
        kind: pick_kind::MINE,
        found_by_party,
        ..PickCandidate::default()
    };
    let hidden_enemy = target(1, 3.0, actor(true, true), pick_object_kind::CREATURE);
    let unfound_mine = target(2, 4.0, mine(false), pick_object_kind::TRIGGER);
    let found_mine = target(3, 4.0, mine(true), pick_object_kind::TRIGGER);
    let crate_ = PickCandidate {
        kind: pick_kind::PLACEABLE,
        ..PickCandidate::default()
    };
    let placeable = target(4, 6.0, crate_, pick_object_kind::PLACEABLE);
    let ground = GroundHit {
        distance_m: 9.0,
        pos: [9.0, 0.0, 0.0],
        walkable: true,
    };

    // (targets, max distance, kind hit, entity hit, distance)
    let cases = [
        (
            vec![hidden_enemy, placeable],
            50.0,
            pick_kind::PLACEABLE,
            4,
            5.5,
        ),
        (
            vec![hidden_enemy, unfound_mine],
            50.0,
            pick_kind::GROUND,
            NO_ID,
            9.0,
        ),
        (
            vec![hidden_enemy, found_mine],
            50.0,
            pick_kind::MINE,
            3,
            3.5,
        ),
        (vec![hidden_enemy], 5.0, pick_kind::NONE, NO_ID, 0.0),
        (
            vec![target(
                5,
                3.0,
                actor(false, true),
                pick_object_kind::CREATURE,
            )],
            50.0,
            pick_kind::ACTOR,
            5,
            2.5,
        ),
    ];
    for (targets, max_m, kind, entity, distance) in cases {
        let hit = pick_world(ray, max_m, &targets, Some(ground));
        assert_eq!((hit.hit_kind, hit.entity_id), (kind, entity), "{targets:?}");
        assert!((hit.distance_m - distance).abs() < 1e-3, "{hit:?}");
        if kind == pick_kind::GROUND {
            assert_eq!((hit.world_pos, hit.walkable), (ground.pos, 1));
        }
    }
    let hit = pick_world(ray, 50.0, &[placeable], None);
    assert_eq!(hit.object_kind, pick_object_kind::PLACEABLE);
    assert_eq!(hit.menu_pos, [6.0, 0.0, 2.25], "above the object's head");
}

/// A world point's window position, and the ray back through it.
#[test]
fn view_camera_projects_and_casts() {
    approved_tests::init_stage_plugins();
    let camera = ViewCamera {
        pos: [0.0, 0.0, 1.0],
        yaw_deg: 30.0,
        pitch_deg: 10.0,
        fov_deg: 70.0,
        viewport: [800.0, 600.0],
    };
    let (origin, ahead) = camera.ray([400.0, 300.0]).expect("the middle has a ray");
    let middle: [f32; 3] = std::array::from_fn(|i| origin[i] + ahead[i] * 10.0);
    let seen = camera.project(middle).expect("projects");
    assert!((seen.x - 400.0).abs() < 0.01 && (seen.y - 300.0).abs() < 0.01);
    assert!((seen.depth - 10.0).abs() < 0.01);
    assert_eq!(seen.flags, screen_flags::IN_FRONT | screen_flags::ON_SCREEN);

    for cursor in [[0.0, 0.0], [100.0, 450.0], [799.0, 1.0]] {
        let (origin, dir) = camera.ray(cursor).expect("ray");
        let point: [f32; 3] = std::array::from_fn(|i| origin[i] + dir[i] * 7.0);
        let back = camera.project(point).expect("projects");
        assert!(
            (back.x - cursor[0]).abs() < 0.05 && (back.y - cursor[1]).abs() < 0.05,
            "{cursor:?} came back as ({}, {})",
            back.x,
            back.y
        );
    }

    let behind: [f32; 3] = std::array::from_fn(|i| origin[i] - ahead[i] * 5.0);
    assert_eq!(camera.project(behind).expect("projects").flags, 0);
    let wide: [f32; 3] = std::array::from_fn(|i| origin[i] + ahead[i] * 0.5);
    let off_screen = [
        wide[0] - 40.0 * ahead[1],
        wide[1] + 40.0 * ahead[0],
        wide[2],
    ];
    assert_eq!(
        camera.project(off_screen).map(|point| point.flags),
        Some(screen_flags::IN_FRONT)
    );
    let flat = ViewCamera {
        viewport: [0.0, 0.0],
        ..camera
    };
    assert_eq!((flat.ray([1.0, 1.0]), flat.project(middle)), (None, None));
}

/// The rig steps by real time, so it turns and zooms while the game is
/// paused. The camera never stands more than 12 metres from the character.
#[test]
fn camera_rig_moves_by_real_time_within_12_metres() {
    approved_tests::init_stage_plugins();
    assert_eq!(MAX_CAMERA_RIG_RADIUS_M, 12.0);
    let feet = [10.0, 20.0, 0.0];
    let pan = |pan| RigInput {
        pan,
        ..RigInput::default()
    };
    // (input, real seconds, yaw after, zoom target after). Row 0 `DEFAULT`
    // turns at 180 deg/s (`camerastyle.2da` `rotation`), starts at 3.2 m
    // distance / 0.45 m height / 7 deg downward pitch / 55 deg FOV, and a
    // frame counts as 0.25 seconds at most.
    let cases = [
        (RigInput::default(), 0.5, 90.0, 3.2),
        (pan(1.0), 0.125, 67.5, 3.2),
        (pan(1.0), 0.5, 45.0, 3.2),
        (
            RigInput {
                pan: -1.0,
                wheel: 2.0,
                ..RigInput::default()
            },
            0.25,
            135.0,
            2.2,
        ),
        (
            RigInput {
                wheel: -100.0,
                ..RigInput::default()
            },
            0.0,
            90.0,
            12.0,
        ),
        (
            RigInput {
                wheel: 100.0,
                pan: 1.0,
                ..RigInput::default()
            },
            0.0,
            90.0,
            1.2,
        ),
    ];
    for (input, real_dt, yaw, target) in cases {
        let mut rig = CameraRig::new(90.0);
        rig.step(
            RigInput {
                leader_yaw: 90.0,
                ..input
            },
            feet,
            real_dt,
        );
        assert!(
            (rig.yaw_deg - yaw).abs() < 1e-3,
            "{input:?}: yaw {}",
            rig.yaw_deg
        );
        assert!(
            (rig.target_distance_m - target).abs() < 1e-4,
            "{input:?}: target {}",
            rig.target_distance_m
        );
        assert_eq!(rig.focus_m, Some([10.0, 20.0, 1.63]));
        let (pos, angles, fov) = rig.shot(60.0, |_, wanted| wanted).expect("a shot");
        let focus = rig.focus_m.unwrap();
        let horiz = ((pos[0] - focus[0]).powi(2) + (pos[1] - focus[1]).powi(2)).sqrt();
        assert!((horiz - rig.distance_m).abs() < 1e-3);
        // Indoor DEFAULT camera sits ~2.08 m above soles (well below indoor ceilings).
        assert!(
            pos[2] < 2.3,
            "indoor DEFAULT camera must stay well below ceiling (got z = {})",
            pos[2]
        );
        assert_eq!((angles, fov), ([7.0, rig.yaw_deg, 0.0], 55.0));
    }

    // Modern WASD+RMB leaves `auto_follow = false` so strafing or backing up
    // never spins the camera behind the turning character.
    let mut steady = CameraRig::new(0.0);
    steady.step(
        RigInput {
            leader_yaw: 90.0,
            leader_moving: true,
            auto_follow: false,
            ..RigInput::default()
        },
        feet,
        0.2,
    );
    assert!(
        steady.yaw_deg.abs() < 1e-3,
        "camera must not auto-spin while strafing with auto_follow=false"
    );

    // Classic KOTOR `camerastyle.2da` rows parse cleanly and yield authentic framing.
    let row =
        |cells: &[&str]| -> Vec<Vec<u8>> { cells.iter().map(|s| s.as_bytes().to_vec()).collect() };
    let styles_2da = fmt_odyssey::twoda::TwoDa {
        columns: row(&[
            "name",
            "distance",
            "pitch",
            "height",
            "speed",
            "rotation",
            "viewangle",
        ]),
        row_labels: (0..=8).map(|i| i.to_string().into_bytes()).collect(),
        cells: vec![
            row(&["DEFAULT", "3.2", "83", "0.45", "20", "180", "55"]),
            row(&["EbonHawk", "1.3", "78", "0.15", "20", "280", "60"]),
            row(&["OutDoor", "6.25", "80", "2", "20", "110", "55"]),
            row(&["Manaan", "4.25", "60", "1", "20", "110", "55"]),
            row(&["E3test", "3", "80", "0.8", "20", "110", "55"]),
            row(&["Highview", "100", "80", "100", "20", "110", "55"]),
            row(&["Chess", "10", "80", "4", "20", "110", "55"]),
            row(&["QAVis", "60", "60", "30", "20", "110", "55"]),
            row(&["Combat", "3.6", "76", "0.55", "20", "90", "55"]),
        ],
        column_separator: b'\t',
        row_separator: b'\t',
    };
    let ebon = session::view_rig::AreaCameraStyles::from_twoda(Some(&styles_2da), 1);
    assert!((ebon.exploration.distance_m - 1.3).abs() < 1e-4);
    assert!((ebon.exploration.pitch_deg - 12.0).abs() < 1e-4);
    assert!((ebon.exploration.height_m - 0.15).abs() < 1e-4);
    assert!((ebon.exploration.fov_deg - 60.0).abs() < 1e-4);
    assert!((ebon.combat.distance_m - 3.6).abs() < 1e-4);
    assert!((ebon.combat.pitch_deg - 14.0).abs() < 1e-4);
    let mut hawk_rig = CameraRig::with_style(0.0, ebon.exploration);
    hawk_rig.step(RigInput::default(), [0.0; 3], 0.016);
    let (hawk_pos, hawk_ang, hawk_fov) = hawk_rig.shot(55.0, |_, w| w).expect("shot");
    assert!(
        (hawk_pos[2] - 1.78).abs() < 0.02,
        "Ebon Hawk z={}",
        hawk_pos[2]
    );
    assert_eq!((hawk_ang[0], hawk_fov), (12.0, 60.0));

    let anchor = [0.0, 0.0, 0.0];
    for (pos, kept) in [
        ([5.0, 0.0, 0.0], [5.0, 0.0, 0.0]),
        ([30.0, 40.0, 0.0], [7.2, 9.6, 0.0]),
    ] {
        let placed = within_radius(pos, anchor, MAX_CAMERA_RIG_RADIUS_M);
        assert!(
            (0..3).all(|i| (placed[i] - kept[i]).abs() < 1e-4),
            "{placed:?}"
        );
    }

    let base = (
        ([1.0, 1.0, 1.0], [0.0, 0.0, 0.0], 75.0),
        Some(sim::target::Look {
            from: [1.0, 1.0, 1.0],
            forward: [1.0, 0.0, 0.0],
        }),
    );
    let far_rig = ([30.0, 40.0, 0.0], [120.0, 45.0, 5.0], 200.0);
    let (shot, aim, placed) = apply_rig_camera(base, far_rig, anchor, false, |_, to| to);
    assert!(placed);
    assert!((0..3).all(|i| (shot.0[i] - [7.2, 9.6, 0.0][i]).abs() < 1e-4));
    assert_eq!((shot.1, shot.2), ([89.0, 45.0, 0.0], 120.0));
    assert_eq!(aim.map(|look| look.from), Some(shot.0));
    let nan_rig = ([f32::NAN, 0.0, 0.0], [0.0; 3], 60.0);
    for (rig, blocked) in [(far_rig, true), (nan_rig, false)] {
        let (shot, _, placed) = apply_rig_camera(base, rig, anchor, blocked, |_, to| to);
        assert_eq!((shot, placed), (base.0, false), "{rig:?} blocked {blocked}");
    }
}

/// Who has the mouse cursor, from the first owner to the last, and when
/// Jedi Academy's crosshair hides.
#[test]
fn cursor_priority_stack() {
    approved_tests::init_stage_plugins();
    use cursor_mode::{FREE, FREE_RMB_ORBIT, LOCKED};
    let free_mod = CursorContext {
        mod_mode: Some(FREE_RMB_ORBIT),
        ..CursorContext::default()
    };
    // (context, owner, mod cursor free, right button orbits)
    let cases = [
        (
            CursorContext::default(),
            CursorOwner::StockLocked,
            false,
            false,
        ),
        (free_mod, CursorOwner::ViewMod, true, false),
        (
            CursorContext {
                rmb_held: true,
                ..free_mod
            },
            CursorOwner::ViewMod,
            false,
            true,
        ),
        (
            CursorContext {
                mod_mode: Some(FREE),
                rmb_held: true,
                ..free_mod
            },
            CursorOwner::ViewMod,
            true,
            false,
        ),
        (
            CursorContext {
                mod_mode: Some(LOCKED),
                ..free_mod
            },
            CursorOwner::StockLocked,
            false,
            false,
        ),
        (
            CursorContext {
                minigame: true,
                ..free_mod
            },
            CursorOwner::Minigame,
            false,
            false,
        ),
        (
            CursorContext {
                photo: true,
                minigame: true,
                ..free_mod
            },
            CursorOwner::PhotoMode,
            false,
            false,
        ),
        (
            CursorContext {
                talking: true,
                photo: true,
                ..free_mod
            },
            CursorOwner::Dialogue,
            false,
            false,
        ),
        (
            CursorContext {
                ui_open: true,
                talking: true,
                rmb_held: true,
                ..free_mod
            },
            CursorOwner::OpenUi,
            false,
            false,
        ),
        (
            CursorContext {
                overlay: true,
                ui_open: true,
                ..free_mod
            },
            CursorOwner::Overlay,
            false,
            false,
        ),
    ];
    for (context, owner, free, orbits) in cases {
        assert_eq!(cursor_owner(context), owner, "{context:?}");
        assert_eq!(mod_cursor_free(context), free, "{context:?}");
        assert_eq!(rmb_orbits(context), orbits, "{context:?}");
    }

    // (mod cursor mode, a combat mode is on, crosshair hidden)
    let crosshair = [
        (None, false, false),
        (Some(LOCKED), false, false),
        (Some(FREE), false, true),
        (Some(FREE_RMB_ORBIT), false, true),
        (None, true, true),
        (Some(LOCKED), true, true),
    ];
    for (mode, active, hidden) in crosshair {
        assert_eq!(crosshair_hidden(mode, active), hidden, "{mode:?} {active}");
    }
}

/// The Options page's Combat Mode row and the combat options' defaults.
#[test]
fn options_combat_rows() {
    approved_tests::init_stage_plugins();
    let vm = |ja_missing: bool, session_rules: Option<&str>, settings: &[(&str, &str)]| {
        let mut vm = ViewModel::default();
        vm.combat.ja_missing = ja_missing;
        vm.combat.modes = vec![CombatModeView {
            mod_id: "kotor".into(),
            title: "Classic KOTOR".into(),
        }];
        vm.session_rules = session_rules.map(str::to_string);
        for (key, value) in settings {
            vm.settings.insert(key.to_string(), value.to_string());
        }
        vm
    };
    let kotor = || CombatChoice::Mod("kotor".into());
    let mode = |value: &str| (COMBAT_MODE_KEY, value.to_string());

    // (JA missing, rules a session keeps, settings, which choices the page
    // offers, the choice in force)
    let cases = [
        (
            false,
            None,
            vec![],
            [true, true, true],
            CombatChoice::JediAcademy,
        ),
        (
            false,
            None,
            vec![mode("kotor")],
            [true, true, true],
            kotor(),
        ),
        (
            false,
            None,
            vec![("game.saber_rules", "advanced".to_string())],
            [true, true, true],
            CombatChoice::Advanced,
        ),
        (
            false,
            None,
            vec![mode("gone")],
            [true, true, true],
            CombatChoice::JediAcademy,
        ),
        (true, None, vec![], [false, false, true], kotor()),
        (true, None, vec![mode("ja")], [false, false, true], kotor()),
        (
            false,
            Some("advanced"),
            vec![mode("ja")],
            [false, true, true],
            CombatChoice::Advanced,
        ),
    ];
    for (ja_missing, rules, settings, offered, chosen) in cases {
        let settings: Vec<(&str, &str)> = settings.iter().map(|(k, v)| (*k, v.as_str())).collect();
        let vm = vm(ja_missing, rules, &settings);
        let choices = combat_choices(&vm);
        let enabled: Vec<bool> = choices.iter().map(|(_, _, on)| *on).collect();
        assert_eq!(enabled, offered, "{ja_missing} {rules:?} {settings:?}");
        assert_eq!(choices[2].1, "Classic KOTOR");
        assert_eq!(
            combat_choice(&vm),
            chosen,
            "{ja_missing} {rules:?} {settings:?}"
        );
    }

    let free = vm(false, None, &[]);
    let kept = vm(false, Some("ja"), &[]);
    let written = |vm: &ViewModel, choice: CombatChoice| combat_choice_settings(vm, &choice).len();
    assert_eq!(
        written(&free, CombatChoice::Advanced),
        2,
        "the saber rules follow"
    );
    assert_eq!(
        written(&kept, CombatChoice::Advanced),
        1,
        "the session keeps its rules"
    );
    assert_eq!(written(&free, kotor()), 1);

    // (settings, controls preset, click-to-move)
    let defaults = [
        (vec![], "classic", false),
        (
            vec![(CONTROLS_PRESET_KEY, "modern"), (CLICK_TO_MOVE_KEY, "true")],
            "modern",
            true,
        ),
        (
            vec![
                (CONTROLS_PRESET_KEY, "joystick"),
                (CLICK_TO_MOVE_KEY, "maybe"),
            ],
            "classic",
            false,
        ),
    ];
    for (settings, preset, click) in defaults {
        let vm = vm(false, None, &settings);
        assert_eq!(
            (controls_preset(&vm), click_to_move(&vm)),
            (preset, click),
            "{settings:?}"
        );
    }
    assert_eq!(mod_setting_key("Kotor", "speed"), "modset.kotor.speed");

    // An old settings file containing the retired `game.coop_unpause` key
    // loads cleanly and drops the key.
    #[cfg(feature = "rig")]
    {
        let tmp = std::env::temp_dir().join(format!(
            "kjk-phase5-9d-retire-coop-unpause-{}.json",
            std::process::id()
        ));
        std::fs::write(
            &tmp,
            r#"{"game.coop_unpause":"ready_vote","game.controls_preset":"modern"}"#,
        )
        .expect("write old settings file");
        let loaded = kjk_game::settings::Settings::load_from(Some(tmp.clone()));
        let _ = std::fs::remove_file(&tmp);
        assert_eq!(loaded.value("game.coop_unpause"), None);
        assert_eq!(loaded.value(CONTROLS_PRESET_KEY), Some("modern"));
    }
}

/// Classic KOTOR HUD polish regressions:
/// - `target_top` is always false in Classic mode (target block always floats over target).
/// - `LBL_PAUSED` and `LBL_CMBTMSG` hide when a mod banner is active (no overlapping pause text).
/// - `hud::hover_tag_at` identifies visible interactive buttons and ignores hidden controls.
#[test]
fn classic_hud_float_banner_and_hover_regressions() {
    approved_tests::init_stage_plugins();
    use fmt_odyssey::gui::{Control, Gui, Rect};
    use ui::bus::BusValue;
    use ui::hud_layer::target_top;
    use ui::screens::hud;
    use ui::vm::{HudView, ViewModel};

    let mut vm = ViewModel {
        hud: Some(HudView::default()),
        ..ViewModel::default()
    };
    vm.settings
        .insert(ui::draw::TARGET_TOP.into(), "true".into());
    assert!(target_top(&vm), "JA mode respects display.target_top");

    vm.bus
        .populate_mode_parts(Some("kjk.kotor.classic_rtwp"), true);
    assert!(
        !target_top(&vm),
        "Classic KOTOR mode always floats the target menu over the target"
    );

    // Pause banner overlap check: with a mod banner active, LBL_PAUSED and LBL_CMBTMSG hide.
    vm.bus.set_core("core.paused", BusValue::Bool(true));
    vm.bus.set_mod(
        "kjk.kotor.classic_rtwp",
        "banner",
        BusValue::Text("PAUSED: Enemy Sighted".into()),
    );
    let ctrl = |tag: &str, left: i32, top: i32| Control {
        tag: tag.into(),
        extent: Rect {
            left,
            top,
            width: 32,
            height: 32,
        },
        ..Control::default()
    };
    assert!(hud::state(&ctrl("LBL_PAUSED", 0, 0), &vm).hidden);
    assert!(hud::state(&ctrl("LBL_CMBTMSG", 0, 0), &vm).hidden);
    assert!(!hud::state(&ctrl("LBL_CMBTMODEMSG", 0, 0), &vm).hidden);

    // Hover hit-testing: visible interactive buttons match; hidden combat buttons are skipped.
    let gui = Gui {
        tag: "mipc28x6".into(),
        extent: Rect {
            left: 0,
            top: 0,
            width: 800,
            height: 600,
        },
        border: None,
        color: None,
        alpha: None,
        controls: vec![
            ctrl("BTN_EQU", 700, 10),
            ctrl("BTN_CLEARALL", 300, 500),
            ctrl("TB_PAUSE", 600, 500),
        ],
        unread: Vec::new(),
    };
    assert_eq!(
        hud::hover_tag_at(&gui, &vm, [710.0, 20.0]).as_deref(),
        Some("BTN_EQU")
    );
    assert_eq!(
        hud::hover_tag_at(&gui, &vm, [310.0, 510.0]),
        None,
        "hidden out-of-combat BTN_CLEARALL must not capture hover"
    );
    assert_eq!(
        hud::hover_tag_at(&gui, &vm, [610.0, 510.0]).as_deref(),
        Some("TB_PAUSE")
    );
}

/// A mod's own options from PR 5.2's real `ModManifest::settings` -> Options ->
/// `SimWorld::mod_settings()` sync so ABI v7 `read_mod_setting` sees live Options edits.
#[test]
fn mod_settings_manifest_options_and_sim_world_sync() {
    approved_tests::init_stage_plugins();
    let manifest = record::ModManifest::from_toml(
        r#"
[mod]
id = "kotor.rtwp"
name = "Classic KOTOR"
version = "0.1.0"
game = "k1"
engine_api = "0.3"

[capabilities]
wasm = true
sim_replace = true

[wasm]
module = "rtwp.wasm"

[wasm.hooks]
kjk_combat_tick = 0

[sim]
replaces = ["combat.action"]
switchable = true
mode_title = "Classic KOTOR (RTwP)"

[settings.auto_pause]
kind = "bool"
label = "Auto Pause"
help = "Pause when an enemy is sighted."
default = true

[settings.difficulty]
kind = "choice"
label = "Ruleset"
choices = ["k1", "tsl"]
default = "k1"

[settings.round_ms]
kind = "int"
label = "Round Length"
default = 3000

[settings.scale]
kind = "float"
label = "Damage Scale"
default = 1.5

[settings.profile_tag]
kind = "string"
label = "Profile Tag"
default = "classic"
"#,
    )
    .expect("valid manifest with PR 5.2 [settings.*]");
    assert_eq!(manifest.settings.len(), 5);

    let solved = vec![record::SolvedMod {
        manifest: manifest.clone(),
        root: std::path::PathBuf::from("mods/kotor-rtwp"),
        profile_index: Some(0),
    }];
    let defaults = session::mod_hooks::resolve_settings_with_indices(&solved, &[(0, 0)]);
    assert_eq!(defaults.len(), 5);

    // Build CombatOptions rows from the manifest specs and exercise live toggling
    // on the Options screen.
    let mut vm = ViewModel::default();
    vm.combat.mod_settings.push(ModSettingsView {
        mod_id: manifest.id.clone(),
        title: manifest.name.clone(),
        settings: manifest
            .settings
            .iter()
            .map(|s| ModSettingView {
                key: s.key.clone(),
                title: s.label.clone(),
                help: s.description.clone(),
                kind: match (s.kind, &s.default) {
                    (record::ModSettingKind::Bool, record::ModSettingValue::Bool(d)) => {
                        ModSettingKind::Bool { default: *d }
                    }
                    (record::ModSettingKind::Choice, record::ModSettingValue::Choice(d)) => {
                        ModSettingKind::Enum {
                            values: s.choices.iter().map(|c| (c.clone(), c.clone())).collect(),
                            default: d.clone(),
                        }
                    }
                    (record::ModSettingKind::Int, record::ModSettingValue::Int(d)) => {
                        ModSettingKind::Int {
                            min: i64::from(i32::MIN),
                            max: i64::from(i32::MAX),
                            step: 1,
                            default: i64::from(*d),
                        }
                    }
                    (record::ModSettingKind::Float, v) => ModSettingKind::Float {
                        default: v.as_f32().unwrap_or(0.0),
                        step: 0.25,
                    },
                    (record::ModSettingKind::String, record::ModSettingValue::String(d)) => {
                        ModSettingKind::Text { default: d.clone() }
                    }
                    _ => ModSettingKind::Bool { default: false },
                },
            })
            .collect(),
    });
    // Row indices: 0 Combat Mode, 1 Controls Preset, 2 Click-to-Move,
    // 3 Clear Target on Ground Click, 4 Steady Hover, 5 Heading,
    // 6 auto_pause (bool), 7 difficulty (choice), 8 round_ms (int), 9 scale (float),
    // 10 profile_tag (text).
    let mut screen = CombatOptions::default();
    let mut intents = Vec::new();
    use ui::screen::Screen as _;
    for row in 6..=9 {
        screen.row("LB_OPTIONS", row, &vm, &mut intents);
    }
    for intent in intents {
        if let ui::intent::Intent::Setting(k, v) = intent {
            vm.settings.insert(k, v);
        }
    }
    assert_eq!(
        vm.settings
            .get(&mod_setting_key("kotor.rtwp", "auto_pause"))
            .map(String::as_str),
        Some("false")
    );
    assert_eq!(
        vm.settings
            .get(&mod_setting_key("kotor.rtwp", "difficulty"))
            .map(String::as_str),
        Some("tsl")
    );
    assert_eq!(
        vm.settings
            .get(&mod_setting_key("kotor.rtwp", "round_ms"))
            .map(String::as_str),
        Some("3001")
    );
    assert_eq!(
        vm.settings
            .get(&mod_setting_key("kotor.rtwp", "scale"))
            .map(String::as_str),
        Some("1.75")
    );

    // Mount an ABI v7 CombatTickHook on a real SimWorld and verify it sees defaults
    // before sync and live Options edits after `apply_ui_mod_settings`.
    type ObservedSettings = Arc<Mutex<Vec<(String, Option<SimSettingValue>)>>>;
    let observed: ObservedSettings = Arc::new(Mutex::new(Vec::new()));
    let observed_hook = Arc::clone(&observed);
    let mut hooks = Hooks::default();
    hooks.mod_ids.insert(0, manifest.id.clone());
    hooks.mod_settings = defaults.clone();
    hooks.sim_modes.push(SimModeSpec {
        mod_index: 0,
        caps: sim::hooks::ModeCaps::COMBAT_ACTION,
        ground_nav: false,
        switchable: true,
    });
    hooks
        .combat_tick
        .insert(
            HookKey {
                mod_index: 0,
                priority: 0,
                entry: 0,
            },
            Box::new(
                move |_ctx: &sim::hooks::CombatStepCtx, host: &mut dyn sim::hooks::SimV7Host| {
                    let mut log = observed_hook.lock().unwrap();
                    log.clear();
                    for key in [
                        "auto_pause",
                        "difficulty",
                        "round_ms",
                        "scale",
                        "profile_tag",
                    ] {
                        log.push((key.to_string(), host.read_mod_setting(0, key)));
                    }
                },
            ),
        )
        .unwrap();

    let mut world = sim::SimWorld::new(sim::WorldConfig::one_seat(), approved_tests::arena())
        .expect("arena world");
    world.set_hooks(hooks);

    // Activate mode 0 and step once -> hook reads manifest defaults.
    let mut activate = sim::TickInput::default();
    activate.act(
        sim::Seat(0),
        Action::SetModMode {
            mod_index: 0,
            active: true,
        },
    );
    let _ = sim::step(&mut world, 1, &activate, 8, sim::StepReason::Authority);
    {
        let got = observed.lock().unwrap();
        assert_eq!(
            got.as_slice(),
            &[
                ("auto_pause".into(), Some(SimSettingValue::Bool(true))),
                (
                    "difficulty".into(),
                    Some(SimSettingValue::Choice {
                        index: 0,
                        value: "k1".into()
                    })
                ),
                ("round_ms".into(), Some(SimSettingValue::Int(3000))),
                ("scale".into(), Some(SimSettingValue::float(1.5))),
                (
                    "profile_tag".into(),
                    Some(SimSettingValue::String("classic".into()))
                ),
            ]
        );
    }

    // Apply live Options edits into `SimWorld::mod_settings_mut()` and step again.
    let updated = apply_ui_mod_settings(&vm.settings, &defaults, world.mod_settings_mut());
    assert_eq!(updated, 4);
    let _ = sim::step(
        &mut world,
        2,
        &sim::TickInput::default(),
        8,
        sim::StepReason::Authority,
    );
    {
        let got = observed.lock().unwrap();
        assert_eq!(
            got.as_slice(),
            &[
                ("auto_pause".into(), Some(SimSettingValue::Bool(false))),
                (
                    "difficulty".into(),
                    Some(SimSettingValue::Choice {
                        index: 1,
                        value: "tsl".into()
                    })
                ),
                ("round_ms".into(), Some(SimSettingValue::Int(3001))),
                ("scale".into(), Some(SimSettingValue::float(1.75))),
                (
                    "profile_tag".into(),
                    Some(SimSettingValue::String("classic".into()))
                ),
            ]
        );
    }
}

/// `frame_flags::CLICK_TO_MOVE` is exposed to View ABI v3 mods with pinned
/// `ViewFrameInfo` layout, and its Options help text reflects live support.
#[test]
fn click_to_move_flag_and_help_text() {
    approved_tests::init_stage_plugins();
    assert_eq!(frame_flags::CLICK_TO_MOVE, 1 << 7);
    assert_eq!(std::mem::size_of::<ViewFrameInfo>(), 32);
    assert_eq!(std::mem::align_of::<ViewFrameInfo>(), 8);

    let on = ViewFrameInfo {
        flags: frame_flags::MODE_ACTIVE | frame_flags::CLICK_TO_MOVE,
        ..ViewFrameInfo::default()
    };
    let off = ViewFrameInfo {
        flags: frame_flags::MODE_ACTIVE,
        ..ViewFrameInfo::default()
    };
    assert!(on.click_to_move());
    assert!(!off.click_to_move());
    assert!(
        !ui::strings::CLICK_TO_MOVE_HELP
            .to_ascii_lowercase()
            .contains("does not work yet"),
        "help text should no longer claim Click-to-Move is unimplemented"
    );
}

/// Classic KOTOR controls preset (`W`/`S` move, `A`/`D` pan, `Z`/`C` strafe,
/// `Q`/`E` cycle hostile targets, `LMB+RMB` forward) vs Modern `WASD + RMB`,
/// and clean restoration of JA controls when switched back.
#[test]
fn classic_kotor_controls_preset_and_hostile_target_cycle() {
    approved_tests::init_stage_plugins();
    // Classic KOTOR active: A/D pan camera, Z/C strafe, Q/E cycle, LMB+RMB forward.
    let classic = resolve_controls(ClassicControlsInput {
        mode_active: true,
        preset: ControlsPreset::Classic,
        move_left: true,
        key_c_held: true,
        key_e_pressed: true,
        lmb_held: true,
        rmb_held: true,
        ..Default::default()
    });
    assert!(classic.classic_active);
    assert!(classic.forward, "LMB+RMB hold moves forward");
    assert!(!classic.strafe_left, "A must pan camera, not strafe");
    assert!(classic.strafe_right, "C strafes right");
    assert_eq!(classic.camera_pan, -1.0, "A pans camera left");
    assert_eq!(classic.target_cycle, 1, "E cycles to next hostile");

    // Z strafes left, D pans right, Q cycles previous, LMB+RMB blocked over HUD.
    let classic_hud = resolve_controls(ClassicControlsInput {
        mode_active: true,
        preset: ControlsPreset::Classic,
        hud_captured: true,
        move_right: true,
        key_z_held: true,
        key_q_pressed: true,
        lmb_held: true,
        rmb_held: true,
        ..Default::default()
    });
    assert!(classic_hud.classic_active);
    assert!(!classic_hud.forward, "HUD capture prevents LMB+RMB forward");
    assert!(classic_hud.strafe_left, "Z strafes left");
    assert!(!classic_hud.strafe_right, "D pans camera, not strafe");
    assert_eq!(classic_hud.camera_pan, 1.0, "D pans camera right");
    assert_eq!(classic_hud.target_cycle, -1, "Q cycles to previous hostile");

    // Modern WASD + RMB preset leaves A/D strafing intact and does not hijack Z/C/Q/E.
    let modern = resolve_controls(ClassicControlsInput {
        mode_active: true,
        preset: ControlsPreset::Modern,
        move_left: true,
        key_c_held: true,
        key_e_pressed: true,
        lmb_held: true,
        rmb_held: true,
        ..Default::default()
    });
    assert!(!modern.classic_active);
    assert!(modern.strafe_left, "A strafes in Modern preset");
    assert!(!modern.strafe_right);
    assert!(!modern.forward);
    assert_eq!(modern.camera_pan, 0.0);
    assert_eq!(modern.target_cycle, 0);

    // Switching back to JA / Advanced (`mode_active = false`) restores JA controls cleanly.
    let ja = resolve_controls(ClassicControlsInput {
        mode_active: false,
        preset: ControlsPreset::Classic,
        move_left: true,
        key_z_held: true,
        key_e_pressed: true,
        lmb_held: true,
        rmb_held: true,
        ..Default::default()
    });
    assert!(!ja.classic_active);
    assert!(
        ja.strafe_left,
        "A restores JA strafe when combat mode is off"
    );
    assert!(!ja.forward);
    assert_eq!(ja.camera_pan, 0.0);
    assert_eq!(ja.target_cycle, 0);

    // Hostile target cycling orders nearest-first with deterministic ID tie-breaking.
    let hostiles = [(30, 8.0), (10, 3.0), (20, 3.0)];
    assert_eq!(cycle_hostile_target(&hostiles, None, 1), Some(10));
    assert_eq!(cycle_hostile_target(&hostiles, Some(10), 1), Some(20));
    assert_eq!(cycle_hostile_target(&hostiles, Some(20), 1), Some(30));
    assert_eq!(cycle_hostile_target(&hostiles, Some(30), 1), Some(10));
    assert_eq!(cycle_hostile_target(&hostiles, Some(10), -1), Some(30));
    assert_eq!(cycle_hostile_target(&hostiles, None, -1), Some(30));
    assert_eq!(cycle_hostile_target(&[], Some(10), 1), None);
}

/// `TB_STEALTH` toggle latch emits a clean rising edge per click even when
/// keyboard stealth is held, and native classic HUD buttons hit-test cleanly.
#[test]
fn tb_stealth_toggle_latch_and_classic_hud_buttons() {
    approved_tests::init_stage_plugins();
    let mut latch = StealthToggleLatch::default();
    assert!(!latch.next_bit(false));

    // Clicking TB_STEALTH with keyboard idle emits a single rising edge.
    latch.request_toggle();
    assert!(latch.is_pending());
    assert!(latch.next_bit(false), "tick 1 emits rising edge");
    assert!(!latch.is_pending());
    assert!(
        !latch.next_bit(false),
        "tick 2 clears bit so next click edges"
    );

    // Second click toggles back off with a fresh rising edge.
    latch.request_toggle();
    assert!(latch.next_bit(false), "tick 3 emits second rising edge");
    assert!(!latch.next_bit(false));

    // Clicking TB_STEALTH while keyboard Stealth is held forces a 0 tick first,
    // then a clean 0 -> 1 rising edge on the next tick.
    assert!(latch.next_bit(true), "keyboard holds stealth bit");
    latch.request_toggle();
    assert!(
        !latch.next_bit(true),
        "drops for one tick to create falling edge"
    );
    assert!(latch.is_pending());
    assert!(latch.next_bit(true), "emits clean rising edge on next tick");
    assert!(!latch.is_pending());

    // Native classic HUD buttons (TB_STEALTH, TB_PAUSE, BTN_SWAPWEAPONS) hit-test
    // when a combat mode is active and ignore clicks when inactive.
    let gui = layout(
        r#"
layout = "mipc28x6"
frame = [640, 480]

[[control]]
tag = "TB_STEALTH"
kind = "button"
left = 10
top = 10
width = 30
height = 30

[[control]]
tag = "TB_PAUSE"
kind = "button"
left = 50
top = 10
width = 30
height = 30

[[control]]
tag = "BTN_SWAPWEAPONS"
kind = "button"
left = 90
top = 10
width = 30
height = 30
"#,
    )
    .expect("classic buttons layout");
    let inactive = vm_with_modes(&["kotor"], &[]);
    let mut active = vm_with_modes(&["kotor"], &["kotor"]);
    active.hud = Some(ui::vm::HudView::default());
    assert_eq!(hud::classic_button_at(&gui, &inactive, [20.0, 20.0]), None);
    // Without stealth capability, clicking TB_STEALTH does nothing.
    assert_eq!(hud::classic_button_at(&gui, &active, [20.0, 20.0]), None);
    active.hud.as_mut().unwrap().can_stealth = true;
    assert_eq!(
        hud::classic_button_at(&gui, &active, [20.0, 20.0]),
        Some(HudAction::Stealth)
    );
    // Leader's own portrait (BTN_CHAR1 / LBL_CHAR1 / LBL_LEVELUP1) opens the
    // Character screen when clicked.
    let leader_gui = layout(
        r#"
layout = "mipc28x6"
frame = [640, 480]

[[control]]
tag = "BTN_CHAR1"
kind = "button"
left = 560
top = 400
width = 64
height = 64
"#,
    )
    .expect("leader portrait layout");
    let mut with_leader = active.clone();
    with_leader.party.push(ui::vm::MemberView::default());
    assert!(hud::leader_portrait_at(
        &leader_gui,
        &with_leader,
        [580.0, 420.0]
    ));
    assert!(!hud::leader_portrait_at(
        &leader_gui,
        &active,
        [580.0, 420.0]
    ));

    // Floating target block buttons take hover & hit priority over the minimap
    // when they overlap (`100726`).
    let overlap_gui = layout(
        r#"
layout = "mipc28x6"
frame = [640, 480]

[[control]]
tag = "BTN_TARGET0"
kind = "button"
left = 20
top = 20
width = 40
height = 40
on_press = "view:rtwp_target_slot:0"

[[control]]
tag = "LBL_MAPBORDER"
kind = "label"
left = 0
top = 0
width = 120
height = 120
"#,
    )
    .expect("overlap layout");
    let mut overlap_vm = active.clone();
    overlap_vm.hud.as_mut().unwrap().minimap = Some(ui::vm::MinimapView::default());
    overlap_vm.target = Some(ui::vm::TargetView {
        hostile: true,
        classic_columns: true,
        actions: vec![ui::vm::TargetAction {
            label: b"Attack".to_vec(),
            icon: "ia_attack".into(),
            count: None,
            cycle: true,
        }],
        ..Default::default()
    });
    assert_eq!(
        hud::hover_tag_at(&overlap_gui, &overlap_vm, [35.0, 35.0]).as_deref(),
        Some("BTN_TARGET0"),
        "target block hover must win over overlapping minimap"
    );

    // Container screen emits InventoryAdd on Take / TakeAll and InventoryDrop on Put.
    use ui::intent::{GameAction, GuiSound, Intent};
    use ui::screen::Screen;
    use ui::screens::container::Container;
    let loot_vm = ViewModel {
        loot: Some(ui::vm::LootView {
            container: 42,
            title: b"Remains".to_vec(),
            rows: vec![ui::vm::LootRow {
                name: b"Medpac".to_vec(),
                icon: None,
                count: 1,
                items: vec![99],
                stacks: vec![1],
                pending: false,
            }],
            give: vec![ui::vm::LootRow {
                name: b"Vibroblade".to_vec(),
                icon: None,
                count: 1,
                items: vec![100],
                stacks: vec![1],
                pending: false,
            }],
        }),
        ..ViewModel::default()
    };
    let mut screen = Container::default();
    let mut out = Vec::new();
    screen.press("BTN_OK", &loot_vm, &mut out);
    assert!(
        out.contains(&Intent::Sound(GuiSound::InventoryAdd)),
        "TakeAll must emit GuiSound::InventoryAdd"
    );
    assert!(out.contains(&Intent::Game(GameAction::TakeAll(42))));
    out.clear();
    screen.row("LB_ITEMS", 0, &loot_vm, &mut out);
    assert!(
        out.contains(&Intent::Sound(GuiSound::InventoryAdd)),
        "taking one item must emit GuiSound::InventoryAdd"
    );
    out.clear();
    screen.press("BTN_GIVEITEMS", &loot_vm, &mut out);
    screen.row("LB_ITEMS", 0, &loot_vm, &mut out);
    assert!(
        out.contains(&Intent::Sound(GuiSound::InventoryDrop)),
        "giving an item must emit GuiSound::InventoryDrop"
    );
    assert_eq!(
        hud::classic_button_at(&gui, &active, [60.0, 20.0]),
        Some(HudAction::Pause)
    );
    assert_eq!(
        hud::classic_button_at(&gui, &active, [100.0, 20.0]),
        Some(HudAction::SwapWeapons)
    );
}

/// PR 5.2's `ModCombatLogBuffer` and `ModFloatingFeedbackBuffer` on `SimWorld`
/// (and their `MOD_NOTICE_TAG_*` wire encodings) format cleanly into combat log
/// lines and floating feedback text/colors.
#[test]
fn mod_combat_log_and_floating_feedback_bridge() {
    approved_tests::init_stage_plugins();
    let mut hooks = Hooks::default();
    hooks.mod_ids.insert(0, "kotor.rtwp".into());
    hooks.sim_modes.push(SimModeSpec {
        mod_index: 0,
        caps: sim::hooks::ModeCaps::COMBAT_ACTION,
        ground_nav: false,
        switchable: true,
    });
    hooks
        .combat_tick
        .insert(
            HookKey {
                mod_index: 0,
                priority: 0,
                entry: 0,
            },
            Box::new(
                |_ctx: &sim::hooks::CombatStepCtx, host: &mut dyn sim::hooks::SimV7Host| {
                    let _ = host.emit_sim_cmd(
                        0,
                        ValidatedSimCmd::EmitCombatLog(SimCmdEmitCombatLog {
                            kind: mod_abi::sim_cmd::EMIT_COMBAT_LOG,
                            flags: 0,
                            actor: 1,
                            target: 2,
                            strref_or_key: 0,
                            category: combat_log_category::ATTACK,
                            pad: 0,
                            args: [14, 9, 17, 1, 15, 0],
                        }),
                    );
                    let _ = host.emit_sim_cmd(
                        0,
                        ValidatedSimCmd::EmitCombatLog(SimCmdEmitCombatLog {
                            kind: mod_abi::sim_cmd::EMIT_COMBAT_LOG,
                            flags: 0,
                            actor: 2,
                            target: 1,
                            strref_or_key: 0,
                            category: combat_log_category::SHIELD,
                            pad: 0,
                            args: [10, 40, 0, 0, 0, 0],
                        }),
                    );
                    let _ = host.emit_sim_cmd(
                        0,
                        ValidatedSimCmd::EmitFloatingFeedback(SimCmdEmitFloatingFeedback {
                            kind: mod_abi::sim_cmd::EMIT_FLOATING_FEEDBACK,
                            flags: 0,
                            entity: 2,
                            strref_or_key: 0,
                            value: 24,
                            feedback_kind: feedback_kind::CRIT,
                            pad: 0,
                        }),
                    );
                    let _ = host.emit_sim_cmd(
                        0,
                        ValidatedSimCmd::EmitFloatingFeedback(SimCmdEmitFloatingFeedback {
                            kind: mod_abi::sim_cmd::EMIT_FLOATING_FEEDBACK,
                            flags: 0,
                            entity: 1,
                            strref_or_key: 0,
                            value: 0,
                            feedback_kind: feedback_kind::DEFLECT,
                            pad: 0,
                        }),
                    );
                },
            ),
        )
        .unwrap();

    let mut world = sim::SimWorld::new(sim::WorldConfig::one_seat(), approved_tests::arena())
        .expect("arena world");
    world.set_hooks(hooks);

    let mut activate = sim::TickInput::default();
    activate.act(
        sim::Seat(0),
        Action::SetModMode {
            mod_index: 0,
            active: true,
        },
    );
    let snap = sim::step(&mut world, 1, &activate, 8, sim::StepReason::Authority);

    let logs = world.take_mod_combat_logs();
    let floaties = world.take_mod_floating_feedback();
    assert_eq!(logs.len(), 2);
    assert_eq!(floaties.len(), 2);

    let names: BTreeMap<u32, &str> = [(1, "Carth"), (2, "Trooper")].into_iter().collect();
    let name_fn = |id: sim::SimId| names.get(&id.0).copied().unwrap_or("Unknown").to_string();
    let no_tlk = |_: u32| None;
    let lines: Vec<String> = logs
        .iter()
        .map(|entry| format_mod_combat_log(entry, &name_fn, &no_tlk))
        .collect();
    assert_eq!(
        lines[0],
        "Carth attacks Trooper: Hit (14 +9 = 23 vs Defense 17) - 15 damage"
    );
    assert_eq!(
        lines[1],
        "Carth's energy shield absorbed 10 damage (40 remaining)"
    );

    let no_tlk_bytes = |_: u32| None;
    let rendered: Vec<String> = floaties
        .iter()
        .filter_map(|entry| format_mod_floating_feedback(entry, &no_tlk_bytes))
        .map(|(bytes, _color)| String::from_utf8(bytes).unwrap())
        .collect();
    assert_eq!(rendered, vec!["Critical Hit! 24", "Deflected"]);

    // Verify the `Notice::Mod` wire payloads emitted for co-op clients decode identically.
    let mut decoded_logs = Vec::new();
    let mut decoded_floaties = Vec::new();
    for (_seat, notice) in world.take_notices() {
        if let sim::notice::Notice::Mod(mn) = notice {
            match mn.tag {
                MOD_NOTICE_TAG_COMBAT_LOG => {
                    decoded_logs.push(
                        decode_mod_combat_log_notice(mn.mod_index, snap.time_ms, &mn.payload)
                            .expect("combat log notice decodes"),
                    );
                }
                MOD_NOTICE_TAG_FLOATING_FEEDBACK => {
                    decoded_floaties.push(
                        decode_mod_floating_feedback_notice(
                            mn.mod_index,
                            snap.time_ms,
                            &mn.payload,
                        )
                        .expect("floating feedback notice decodes"),
                    );
                }
                _ => {}
            }
        }
    }
    assert_eq!(decoded_logs, logs);
    assert_eq!(decoded_floaties, floaties);
}

/// The Combat Mode option and the Switch Combat Mode key both send
/// `SetModMode` actions. A mod that cannot be switched is never turned off.
#[test]
fn combat_mode_switches_send_set_mod_mode() {
    approved_tests::init_stage_plugins();
    let spec = |mod_index, switchable| SimModeSpec {
        mod_index,
        caps: sim::hooks::ModeCaps::COMBAT_ACTION,
        ground_nav: false,
        switchable,
    };
    let specs = [spec(0, true), spec(1, false), spec(2, true)];
    let set = |mod_index, active| Action::SetModMode { mod_index, active };

    // (preferred, modes on, what the Switch Combat Mode key sends)
    let switches = [
        (None, vec![], vec![set(0, true)]),
        (Some(2), vec![], vec![set(2, true)]),
        (Some(1), vec![1], vec![set(0, true)]),
        (None, vec![0], vec![set(0, false)]),
        (Some(0), vec![1, 2], vec![set(2, false)]),
    ];
    for (preferred, on, sent) in switches {
        assert_eq!(
            switch_mode_actions(preferred, &specs, &on),
            sent,
            "{preferred:?} {on:?}"
        );
    }

    // (the option's mode, modes on, what the option sends)
    let options = [
        (Some(2), vec![0], vec![set(0, false), set(2, true)]),
        (Some(0), vec![0, 1], vec![]),
        (None, vec![0, 1, 2], vec![set(0, false), set(2, false)]),
        (Some(1), vec![2], vec![set(2, false)]),
    ];
    for (target, on, sent) in options {
        assert_eq!(
            set_mode_actions(target, &specs, &on),
            sent,
            "{target:?} {on:?}"
        );
    }
}
