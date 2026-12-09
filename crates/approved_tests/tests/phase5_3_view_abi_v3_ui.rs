//! PR 5.3: View ABI v3, UI Data Bus v2, KOTOR's own HUD controls while a
//! mod's combat mode is on, the camera rig, the mouse cursor's owners, the
//! Options page's combat rows, and switching combat modes during play.
//!
//! These tests need no game data and no features.

use fmt_odyssey::gui::{Control, Gui};
use mod_abi::view::{
    MAX_BUS_KEYS_PER_MOD, MAX_CAMERA_RIG_RADIUS_M, MAX_CURSOR_ICON_BYTES, MAX_UI_EVENT_ID_BYTES,
    PickCandidate, VIEW_ABI_VERSION, VIEW_ABI_VERSION_V2, ViewFrameInfo, ViewUiEvent, cursor_icon,
    cursor_mode, frame_flags, imports, min_view_abi_for_import, pick_kind, pick_object_kind,
    screen_flags, view_abi_supported,
};
use session::combat_mode::{set_mode_actions, switch_mode_actions};
use session::view_rig::{
    CameraRig, CursorContext, CursorOwner, GroundHit, PickTarget, RigInput, ViewCamera,
    apply_rig_camera, crosshair_hidden, cursor_owner, mod_cursor_free, pick_world, rmb_orbits,
    within_radius,
};
use sim::action::Action;
use sim::hooks::{NO_ID, SimModeSpec};
use ui::bus::{
    BusValue, HudAction, MAX_MOD_BUS_KEYS, MODE_ACTIVE_KEY, UiAction, UiDataBus, UiEventKind,
    mode_active_key, parse_ui_action,
};
use ui::layout_files;
use ui::paint::ControlState;
use ui::screens::combat_options::{
    CLICK_TO_MOVE_KEY, COMBAT_MODE_KEY, CONTROLS_PRESET_KEY, COOP_UNPAUSE_KEY, CombatChoice,
    click_to_move, combat_choice, combat_choice_settings, combat_choices, controls_preset,
    coop_unpause, mod_setting_key, parse_mod_settings,
};
use ui::screens::hud;
use ui::tokens::UiTokens;
use ui::vm::{CombatModeView, ModSettingKind, ViewModel};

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
/// are on.
fn vm_with_modes(known: &[&str], active: &[&str]) -> ViewModel {
    let mut vm = ViewModel::default();
    vm.bus
        .populate_modes(known.iter().copied(), active.iter().copied());
    vm
}

/// The ABI version range the host accepts, and the version each hostcall
/// needs.
#[test]
fn view_abi_v3_versions_and_imports() {
    assert_eq!(VIEW_ABI_VERSION, 3);
    for (version, supported) in [(0, false), (1, true), (2, true), (3, true), (4, false)] {
        assert_eq!(view_abi_supported(version), supported, "version {version}");
    }
    let cases = [
        (imports::V3.as_slice(), Some(VIEW_ABI_VERSION)),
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
    assert_eq!(hud::LAYOUT, "mipc28x6");
    let off = vm_with_modes(&["kotor"], &[]);
    let on = vm_with_modes(&["kotor"], &["kotor"]);
    let mut paused = vm_with_modes(&["kotor"], &["kotor"]);
    paused.bus.populate_core(None, None, false, true);
    assert!(!hud::classic(&off) && hud::classic(&on));

    // (tag, unhide, hidden with no mode, hidden in a mode, hidden in a
    // mode while paused)
    let cases = [
        ("TB_PAUSE", false, true, false, false),
        ("TB_STEALTH", false, true, false, false),
        ("TB_SOLO", false, true, false, false),
        ("BTN_CLEARALL", false, true, false, false),
        ("BTN_CLEARONE", false, true, false, false),
        ("BTN_ACTIONUP0", false, true, false, false),
        ("BTN_ACTIONDOWN0", false, true, false, false),
        ("LBL_QUEUE0", false, true, false, false),
        ("LBL_COMBATBG1", false, true, false, false),
        (hud::SWAP, false, true, false, false),
        ("LBL_PAUSED", false, false, true, false),
        ("LBL_CMBTMODEMSG", false, true, true, false),
        ("LBL_MAP", false, true, true, true),
        ("LBL_MAP", true, false, false, false),
    ];
    for (tag, unhide, no_mode, mode, mode_paused) in cases {
        let mut control = Control {
            tag: tag.into(),
            ..Control::default()
        };
        control.own.unhide = unhide;
        let hidden = |vm: &ViewModel| hud::state(&control, vm).hidden;
        assert_eq!(
            (hidden(&off), hidden(&on), hidden(&paused)),
            (no_mode, mode, mode_paused),
            "{tag} (unhide {unhide})"
        );
    }
}

/// `when_mode_active` shows a control only while any mode, or one named
/// mode, is on.
#[test]
fn when_mode_active_condition() {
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
}

/// A world pick hits the nearest object a view mod may see, or the ground.
/// Objects it may not see are passed through, so a pick never shows where
/// a hidden enemy or an undiscovered mine stands.
#[test]
fn world_pick_skips_what_a_view_mod_may_not_see() {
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
    assert_eq!(MAX_CAMERA_RIG_RADIUS_M, 12.0);
    let feet = [10.0, 20.0, 0.0];
    let pan = |pan| RigInput {
        pan,
        ..RigInput::default()
    };
    // (input, real seconds, yaw after, zoom target after). The pan keys
    // turn the rig 120 degrees a second, and a frame counts as 0.25 seconds
    // at most.
    let cases = [
        (RigInput::default(), 0.5, 90.0, 6.0),
        (pan(1.0), 0.125, 75.0, 6.0),
        (pan(1.0), 0.5, 60.0, 6.0),
        (
            RigInput {
                pan: -1.0,
                wheel: 2.0,
                ..RigInput::default()
            },
            0.25,
            120.0,
            4.5,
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
            1.5,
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
        assert_eq!(rig.target_distance_m, target, "{input:?}");
        assert_eq!(rig.focus_m, Some([10.0, 20.0, 1.4]));
        let (pos, angles, fov) = rig.shot(60.0, |_, wanted| wanted).expect("a shot");
        let focus = rig.focus_m.unwrap();
        let apart: [f32; 3] = std::array::from_fn(|i| pos[i] - focus[i]);
        let distance = sim::math::dot(apart, apart).sqrt();
        assert!((distance - rig.distance_m).abs() < 1e-3);
        assert_eq!((angles, fov), ([rig.pitch_deg, rig.yaw_deg, 0.0], 60.0));
    }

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

    // (settings, controls preset, click-to-move, co-op unpause)
    let defaults = [
        (vec![], "classic", true, "caller_or_host"),
        (
            vec![
                (CONTROLS_PRESET_KEY, "modern"),
                (CLICK_TO_MOVE_KEY, "false"),
                (COOP_UNPAUSE_KEY, "ready_vote"),
            ],
            "modern",
            false,
            "ready_vote",
        ),
        (
            vec![
                (CONTROLS_PRESET_KEY, "joystick"),
                (CLICK_TO_MOVE_KEY, "maybe"),
                (COOP_UNPAUSE_KEY, "anyone"),
            ],
            "classic",
            true,
            "caller_or_host",
        ),
    ];
    for (settings, preset, click, unpause) in defaults {
        let vm = vm(false, None, &settings);
        assert_eq!(
            (controls_preset(&vm), click_to_move(&vm), coop_unpause(&vm)),
            (preset, click, unpause),
            "{settings:?}"
        );
    }
    assert_eq!(mod_setting_key("Kotor", "speed"), "modset.kotor.speed");
}

/// A mod's own options from the `[settings.<key>]` tables of its mod.toml.
#[test]
fn mod_settings_tables() {
    let parsed = parse_mod_settings(
        r#"
[mod]
id = "kotor"

[settings.auto_pause]
type = "bool"
title = "Auto Pause"
default = true

[settings.difficulty]
type = "enum"
values = ["easy", { value = "hard", title = "Hard" }]
default = "hard"

[settings.rounds]
type = "int"
min = 1
max = 9
step = 2
"#,
    )
    .expect("valid settings");
    let kinds: Vec<(&str, &str, ModSettingKind)> = (parsed.iter())
        .map(|setting| {
            (
                setting.key.as_str(),
                setting.title.as_str(),
                setting.kind.clone(),
            )
        })
        .collect();
    assert_eq!(
        kinds,
        [
            (
                "auto_pause",
                "Auto Pause",
                ModSettingKind::Bool { default: true }
            ),
            (
                "difficulty",
                "difficulty",
                ModSettingKind::Enum {
                    values: vec![
                        ("easy".into(), "easy".into()),
                        ("hard".into(), "Hard".into())
                    ],
                    default: "hard".into(),
                },
            ),
            (
                "rounds",
                "rounds",
                ModSettingKind::Int {
                    min: 1,
                    max: 9,
                    step: 2,
                    default: 1,
                },
            ),
        ]
    );
    assert_eq!(parse_mod_settings("[mod]\nid = \"x\"\n"), Ok(Vec::new()));

    let refused = [
        "[settings.a]\ntype = \"float\"\n",
        "[settings.Big]\ntype = \"bool\"\n",
        "[settings.a]\ntype = \"enum\"\nvalues = []\n",
        "[settings.a]\ntype = \"enum\"\nvalues = [\"x\"]\ndefault = \"y\"\n",
        "[settings.a]\ntype = \"int\"\nmin = 5\nmax = 1\n",
        "[settings.a]\ntype = \"int\"\nmin = 1\nmax = 5\ndefault = 9\n",
        "[settings.a]\ntype = \"int\"\nmax = 5\n",
        "settings = 3\n",
    ];
    for text in refused {
        assert!(parse_mod_settings(text).is_err(), "{text}");
    }
}

/// The Combat Mode option and the Switch Combat Mode key both send
/// `SetModMode` actions. A mod that cannot be switched is never turned off.
#[test]
fn combat_mode_switches_send_set_mod_mode() {
    let spec = |mod_index, switchable| SimModeSpec {
        mod_index,
        combat_action: true,
        combat_ai: false,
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
