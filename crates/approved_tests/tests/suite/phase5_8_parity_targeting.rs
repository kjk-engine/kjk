//! The Classic mode's targeting, reticle and target block, checked against
//! KOTOR (`PARITY-FIXES.md`, reports R1, R5, R13, R18, R22 and R23).
//!
//! - A click selects an object, and a second click on it performs its
//!   default action (R13).
//! - The selection follows KOTOR's passive selection: a selected object
//!   stays selected within 30 metres and in sight, for one second out of
//!   sight, and for 1.5 seconds after a selected enemy dies in combat (R13).
//! - The name block floats 1.75 metres above a creature's soles (R1).
//! - A world pick stands a creature on its soles, keeps the object under
//!   the cursor when the player asks for that, and takes the nearest head
//!   when the cursor is over no object (R23).
//! - A friendly creature's block has no columns, and a hostile's block
//!   always has three (R5, R22).
//! - The player can open a container and take its items while the party is
//!   in combat, as in K1 (R13).
//! - K1 sizes the target's name bar to its name, and the block under it
//!   moves with the name's bottom (R6).
//! - The game finds the middle of the container screen's item list, where
//!   K1 moves the pointer when the screen opens (R3).
//! - A click on a reticle reaches the creature under it, because K1's
//!   reticle is a label that never takes the pointer (R23).

use fmt_odyssey::gui::{Control, Gui, Rect};
use mod_abi::view::{PickCandidate, pick_kind, pick_object_kind};
use session::view_rig::{
    GroundHit, PickTarget, Selectable, SelectionFrame, SelectionMemory, classic_click,
    classic_select, creature_menu_point, nearest_head, pick_world, pick_world_held, soles_of,
};
use sim::{SimWorld, WorldConfig};
use ui::bus::{BusValue, MODE_ACTIVE_KEY};
use ui::screens::hud::{FloatHold, any_blocking_at, fit_name, floated};
use ui::vm::{TargetAction, TargetPoint, TargetView, ViewModel};

/// A click on another object selects it and does nothing else. A second
/// click on the selected object performs its default action. A click on
/// empty ground keeps the target, unless the player's option clears it.
#[test]
fn a_click_selects_and_a_second_click_acts() {
    approved_tests::init_stage_plugins();
    const A: Option<u32> = Some(1);
    const B: Option<u32> = Some(2);
    // The selected object, the object under the cursor, the option, and the
    // selection and default action wanted.
    let cases = [
        (B, A, false, (A, false)),
        (A, A, false, (A, true)),
        (A, None, false, (A, false)),
        (A, None, true, (None, false)),
        (None, A, false, (A, false)),
    ];
    for (current, hovered, clear, wanted) in cases {
        assert_eq!(
            classic_click(current, hovered, clear),
            wanted,
            "selected {current:?}, clicked {hovered:?}, clearing {clear}"
        );
    }
}

/// An object within the selection range.
fn near(id: u32, away_m: f32, in_cone: bool, hostile: bool) -> Selectable {
    Selectable {
        id,
        angle_deg: id as f32,
        away_m,
        in_cone,
        hostile,
        creature: true,
        mine: false,
    }
}

/// One frame of a selection scenario: the objects near, the selection
/// after the frame's click, whether that object is dead, whether the party
/// is in combat, the time, the objects in sight, and the selection wanted.
struct Step {
    near: Vec<Selectable>,
    current: Option<u32>,
    down: bool,
    combat: bool,
    now_ms: u64,
    seen: &'static [u32],
    wanted: Option<u32>,
}

/// Runs `steps` in order through one memory, feeding each step the
/// selection the last one chose when the step names none.
fn run(what: &str, steps: Vec<Step>) {
    let mut memory = SelectionMemory::default();
    let mut chosen = None;
    for (at, step) in steps.into_iter().enumerate() {
        let frame = SelectionFrame {
            near: &step.near,
            current: step.current.or(chosen),
            current_down: step.down,
            in_combat: step.combat,
            now_ms: step.now_ms,
        };
        chosen = classic_select(&mut memory, frame, |id| step.seen.contains(&id));
        assert_eq!(chosen, step.wanted, "{what}, step {at}");
    }
}

/// A step out of combat where every object near is in sight.
fn calm(near: Vec<Selectable>, current: Option<u32>, now_ms: u64, wanted: Option<u32>) -> Step {
    Step {
        near,
        current,
        down: false,
        combat: false,
        now_ms,
        seen: &[1, 2, 3, 4],
        wanted,
    }
}

#[test]
fn the_selection_follows_kotors_passive_selection() {
    approved_tests::init_stage_plugins();
    // A friendly object 25 m away behind the character stays selected.
    // At 31 m it has left the list, and the nearest object in the cone is
    // taken.
    let behind = near(1, 25.0, false, false);
    let ahead = near(2, 6.0, true, false);
    run(
        "kept within 30 metres in any direction",
        vec![
            calm(vec![behind, ahead], Some(1), 0, Some(1)),
            calm(vec![ahead], None, 100, Some(2)),
        ],
    );

    // A selected object out of sight stays selected for one second.
    let lost = |now_ms, wanted| Step {
        seen: &[],
        ..calm(vec![near(1, 8.0, true, false)], None, now_ms, wanted)
    };
    run(
        "kept for one second out of sight",
        vec![
            calm(vec![near(1, 8.0, true, false)], Some(1), 0, Some(1)),
            lost(100, Some(1)),
            lost(1_000, Some(1)),
            lost(1_100, None),
        ],
    );

    // In combat, a dead enemy stays selected for 1.5 seconds while another
    // living enemy is near. The dead one has left the list.
    let other = near(2, 10.0, true, true);
    let dead = |now_ms, wanted| Step {
        near: vec![other],
        current: None,
        down: true,
        combat: true,
        now_ms,
        seen: &[1, 2],
        wanted,
    };
    run(
        "a dead enemy kept for 1.5 seconds in combat",
        vec![
            Step {
                combat: true,
                ..calm(vec![near(1, 5.0, true, true), other], Some(1), 0, Some(1))
            },
            dead(100, Some(1)),
            dead(1_500, Some(1)),
            dead(1_700, Some(2)),
        ],
    );

    // An enemy that comes into sight is selected at once, when the party
    // has seen no enemy for 10 seconds.
    let friend = near(1, 3.0, true, false);
    let enemy = near(2, 20.0, false, true);
    run(
        "an enemy sighted is selected",
        vec![
            calm(vec![friend], Some(1), 0, Some(1)),
            Step {
                seen: &[1],
                ..calm(vec![friend, enemy], None, 100, Some(1))
            },
            calm(vec![friend, enemy], None, 200, Some(2)),
        ],
    );
}

/// The block over a creature floats 1.75 metres above its soles, not above
/// the middle of its movement box, which stands 0.61 metres higher (R1).
#[test]
fn the_name_block_floats_over_the_soles() {
    approved_tests::init_stage_plugins();
    let mut world =
        SimWorld::new(WorldConfig::one_seat(), approved_tests::arena()).expect("the arena");
    let creature = world.snapshot().entities[0];
    assert!(creature.player.is_some(), "the arena's first entity moves");
    let soles = soles_of(&creature);
    let below = creature.position[2] - soles[2];
    assert!(
        (below - 0.6096).abs() < 0.001,
        "the soles stand {below} m below"
    );
    for (tag, lift) in [("end_trask", 1.75), ("Zaalbar", 2.0), ("hk47", 2.0)] {
        let point = creature_menu_point(&creature, tag);
        let over = point[2] - soles[2];
        assert!(
            (over - lift).abs() < 0.001,
            "{tag}: {over} m over the soles"
        );
    }
}

/// A character as a world pick sees it, standing at `x` metres with its
/// soles on the ground. Its radius is Trask's `hitradius`, 0.25 metres.
fn character(entity_id: u32, x: f32, y: f32) -> PickTarget {
    PickTarget {
        entity_id,
        candidate: PickCandidate {
            kind: pick_kind::ACTOR,
            ..PickCandidate::default()
        },
        object_kind: pick_object_kind::CREATURE,
        flags: 0,
        feet_m: [x, y, 0.0],
        radius_m: 0.25,
        height_m: 1.8,
    }
}

/// A ray across the ground at `height` metres, `y` metres to the side.
fn ray_at(y: f32, height: f32) -> ([f32; 3], [f32; 3]) {
    ([0.0, y, height], [1.0, 0.0, 0.0])
}

const WALL: GroundHit = GroundHit {
    distance_m: 20.0,
    pos: [20.0, 0.0, 0.0],
    walkable: false,
};

#[test]
fn a_world_pick_tests_each_character_from_its_soles() {
    approved_tests::init_stage_plugins();
    // Two characters 0.6 m apart at the same depth (R23).
    let pair = [character(1, 5.0, -0.3), character(2, 5.0, 0.3)];
    let hit = |ray| pick_world(ray, 40.0, &pair, Some(WALL)).entity_id;
    assert_eq!(hit(ray_at(0.0, 1.0)), mod_abi::NO_ID, "the gap");
    assert_eq!(hit(ray_at(-0.3, 0.3)), 1, "the first one's shin");
    assert_eq!(hit(ray_at(0.3, 1.7)), 2, "the second one's head");
    assert_eq!(
        hit(ray_at(0.3, 2.0)),
        mod_abi::NO_ID,
        "above the second one"
    );

    // With Steady Hover on, the object under the cursor last frame stays
    // the pick while the ray still meets it, even with a nearer one in
    // front. Without it, the nearer one is taken.
    let row = [character(1, 5.0, 0.0), character(2, 5.3, 0.0)];
    let held = |held| pick_world_held(ray_at(0.0, 1.0), 40.0, &row, Some(WALL), held).entity_id;
    assert_eq!(held(None), 1);
    assert_eq!(held(Some(2)), 2);
    assert_eq!(held(Some(7)), 1, "an object the ray misses is not kept");
}

/// When the cursor is over no object, the object whose head is nearest the
/// cursor is taken, within 10% of the window's diagonal (R23).
#[test]
fn the_nearest_head_takes_the_cursor_over_no_object() {
    approved_tests::init_stage_plugins();
    let viewport = [800.0, 600.0];
    let heads = [
        (1, [300.0, 200.0]),
        (2, [360.0, 200.0]),
        (3, [600.0, 500.0]),
    ];
    let take =
        |cursor, seen: &[u32]| nearest_head(cursor, viewport, heads, |id| seen.contains(&id));
    assert_eq!(take([340.0, 210.0], &[1, 2, 3]), Some(2));
    assert_eq!(take([320.0, 210.0], &[1, 2, 3]), Some(1));
    assert_eq!(
        take([340.0, 210.0], &[1, 3]),
        Some(1),
        "the nearest in sight"
    );
    // The reach is 100 pixels at 800 by 600.
    assert_eq!(take([600.0, 399.0], &[1, 2, 3]), None);
    assert_eq!(take([600.0, 401.0], &[1, 2, 3]), Some(3));
}

/// A layout control with `bind_size` takes its size from the bus and keeps
/// its middle, so a reticle can shrink with distance.
#[test]
fn bind_size_resizes_a_control_around_its_middle() {
    approved_tests::init_stage_plugins();
    let mut control = Control {
        tag: "LBL_RTWP_TARGET_RETICLE".into(),
        extent: Rect {
            left: 100,
            top: 100,
            width: 64,
            height: 64,
        },
        ..Control::default()
    };
    control.own.bind_size = Some("core.test.reticle_size".into());
    let gui = probe_hud(vec![control]);
    let mut vm = ViewModel::default();
    let small = Rect {
        left: 124,
        top: 124,
        width: 16,
        height: 16,
    };
    // A size that is not a positive number leaves the layout's size.
    for (value, wanted) in [
        (BusValue::Float(16.0), Some(small)),
        (BusValue::Float(-1.0), None),
    ] {
        vm.bus.set_core("core.test.reticle_size", value);
        let moved = vm.bus.positioned(&gui, |at| at);
        let extent = moved
            .as_ref()
            .and_then(|gui| gui.find("LBL_RTWP_TARGET_RETICLE"))
            .map(|control| control.extent);
        assert_eq!(extent, wanted);
    }
}

/// A 800 by 600 HUD with K1's arrow area and the Classic mode's two
/// reticles, as K1's layer binds them. The bus keys are `core.test.*`.
fn reticle_hud() -> Gui {
    let rect = |left, top, width, height| Rect {
        left,
        top,
        width,
        height,
    };
    let reticle = |tag: &str, key: &str| {
        let mut control = Control {
            tag: tag.into(),
            extent: rect(0, 0, 64, 64),
            ..Control::default()
        };
        let own = &mut control.own;
        own.bind_icon = Some(format!("core.test.{key}_icon"));
        own.bind_pos = Some(format!("core.test.{key}"));
        own.bind_edge = Some(format!("core.test.{key}_arrow"));
        own.bind_behind = Some(format!("core.test.{key}_behind"));
        control
    };
    let margin = Control {
        tag: "LBL_ARROW_MARGIN".into(),
        extent: rect(3, 129, 794, 333),
        ..Control::default()
    };
    probe_hud(vec![
        margin,
        reticle("TARGET", "target"),
        reticle("HOVER", "hover"),
    ])
}

/// An 800 by 600 HUD that holds `controls`.
fn probe_hud(controls: Vec<Control>) -> Gui {
    Gui {
        extent: Rect {
            left: 0,
            top: 0,
            width: 800,
            height: 600,
        },
        controls,
        tag: "probe".into(),
        border: None,
        color: None,
        alpha: None,
        unread: Vec::new(),
    }
}

/// The reticles are labels, and in K1 a label never takes the pointer. A
/// click on the selected target's reticle or on the hover brackets reaches
/// the creature under them. Any other HUD label, such as the name bar,
/// keeps the click from reaching the world.
#[test]
fn a_click_on_a_reticle_reaches_the_creature_under_it() {
    approved_tests::init_stage_plugins();
    let label = |tag: &str, left| Control {
        tag: tag.into(),
        extent: Rect {
            left,
            top: 100,
            width: 64,
            height: 64,
        },
        ..Control::default()
    };
    let gui = probe_hud(vec![
        label("LBL_RTWP_TARGET_RETICLE", 100),
        label("LBL_RTWP_RETICLE", 300),
        label("LBL_PROBE_NAME", 500),
    ]);
    let vm = ViewModel::default();
    let blocks = |x| any_blocking_at(&gui, &vm, [x, 130.0]);
    assert!(!blocks(130.0), "the selected target's reticle");
    assert!(!blocks(330.0), "the hover brackets");
    assert!(blocks(530.0), "another label");
}

/// K1 keeps the selected target's reticle 32 pixels inside its arrow area
/// (3, 129, 794 by 333 on its 800 by 600 HUD). Near a side, the reticle
/// becomes a 32-pixel arrow at that side, pointing out. A target behind the
/// camera always gets an arrow at the left or right side. The hover
/// brackets have no arrow, so they hide near the sides (R23).
#[test]
fn the_target_reticle_becomes_an_arrow_near_the_edge() {
    approved_tests::init_stage_plugins();
    use std::f32::consts::{FRAC_PI_2, PI};
    let gui = reticle_hud();
    let mut vm = ViewModel::default();
    let bus = &mut vm.bus;
    bus.set_core(
        "core.test.target_icon",
        BusValue::Icon(Some("combatreticle".into())),
    );
    bus.set_core(
        "core.test.target_arrow",
        BusValue::Icon(Some("hostilearrow".into())),
    );
    bus.set_core(
        "core.test.hover_icon",
        BusValue::Icon(Some("hostilereticle".into())),
    );
    // (what, control, point, behind, wanted place and size, wanted picture
    // and turn). No place means that the control hides.
    let ring = ("combatreticle", 0.0);
    let arrow = |turn| ("hostilearrow", turn);
    let cases = [
        (
            "a point in the middle",
            "TARGET",
            [400.0, 300.0],
            false,
            Some([368, 268, 64]),
            ring,
        ),
        (
            "a point at the left",
            "TARGET",
            [10.0, 300.0],
            false,
            Some([3, 284, 32]),
            arrow(0.0),
        ),
        (
            "a point at the top right",
            "TARGET",
            [790.0, 100.0],
            false,
            Some([765, 129, 32]),
            arrow(PI),
        ),
        (
            "a point above",
            "TARGET",
            [400.0, 140.0],
            false,
            Some([384, 129, 32]),
            arrow(FRAC_PI_2),
        ),
        (
            "a point below",
            "TARGET",
            [400.0, 500.0],
            false,
            Some([384, 430, 32]),
            arrow(-FRAC_PI_2),
        ),
        (
            "behind, low left",
            "TARGET",
            [200.0, 300.0],
            true,
            Some([765, 284, 32]),
            arrow(PI),
        ),
        (
            "behind, high right",
            "TARGET",
            [600.0, 200.0],
            true,
            Some([3, 384, 32]),
            arrow(0.0),
        ),
        (
            "behind, above",
            "TARGET",
            [600.0, 100.0],
            true,
            Some([3, 430, 32]),
            arrow(0.0),
        ),
        (
            "brackets in the middle",
            "HOVER",
            [400.0, 300.0],
            false,
            Some([368, 268, 64]),
            ("hostilereticle", 0.0),
        ),
        (
            "brackets above",
            "HOVER",
            [400.0, 140.0],
            false,
            None,
            ("", 0.0),
        ),
    ];
    let mut wrong = Vec::new();
    for (what, tag, [x, y], behind, place, (picture, turn)) in cases {
        let key = if tag == "TARGET" { "target" } else { "hover" };
        let bus = &mut vm.bus;
        bus.set_core(
            &format!("core.test.{key}"),
            BusValue::Vec2 {
                x,
                y,
                visible: true,
            },
        );
        bus.set_core(&format!("core.test.{key}_behind"), BusValue::Bool(behind));
        let moved = vm.bus.positioned(&gui, |at| at).expect("the reticles move");
        let shown = moved.find(tag).map(|control| {
            let mut state = ui::paint::ControlState::default();
            vm.bus.apply_bindings(control, &mut state);
            let extent = control.extent;
            (
                [extent.left, extent.top, extent.width],
                extent.height == extent.width,
                state.fill.unwrap_or_else(String::new),
                state.spin,
            )
        });
        let ok = match (shown.clone(), place) {
            (Some((at, square, fill, spin)), Some(place)) => {
                at == place && square && fill == picture && (spin - turn).abs() < 1e-6
            }
            (None, None) => true,
            _ => false,
        };
        if !ok {
            wrong.push(format!("{what}: {shown:?}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// How the HUD shows `tag` for `target` while the Classic mode is on.
fn shown(tag: &str, target: &TargetView, pad: bool) -> ui::paint::ControlState {
    let mut vm = ViewModel {
        target: Some(target.clone()),
        pad_playing: pad,
        ..ViewModel::default()
    };
    vm.bus.set_core(MODE_ACTIVE_KEY, BusValue::Bool(true));
    // The Classic mode provides KOTOR's HUD and controls.
    vm.bus
        .populate_mode_parts(Some("kjk.kotor.classic_rtwp"), true);
    let control = Control {
        tag: tag.into(),
        ..Control::default()
    };
    ui::screens::hud::state(&control, &vm)
}

/// A friendly creature's block shows its name and its health bar and no
/// column (R5). A hostile's block always has three columns in their places.
/// Each frame is K1's own art. An empty column's frame is drawn at half
/// opacity and not in grey, and the column has no icon. The grenade column
/// shows the stack. With a mouse no column stays highlighted (R22).
#[test]
fn the_target_block_shows_kotors_columns() {
    approved_tests::init_stage_plugins();
    let friend = TargetView {
        name: b"Trask Ulgo".to_vec(),
        hp: Some((100, 100)),
        ..TargetView::default()
    };
    for (tag, hidden) in [
        ("LBL_NAME", false),
        ("PB_HEALTH", false),
        ("BTN_TARGET0", true),
        ("LBL_TARGET0", true),
    ] {
        assert_eq!(
            shown(tag, &friend, false).hidden,
            hidden,
            "a friend's {tag}"
        );
    }

    let column = |icon: &str, count| TargetAction {
        icon: icon.into(),
        count,
        ..TargetAction::default()
    };
    let enemy = TargetView {
        name: b"Sith Soldier".to_vec(),
        hostile: true,
        hp: Some((40, 50)),
        actions: vec![
            column("i_attack", None),
            TargetAction::default(),
            column("i_fraggren", Some(3)),
        ],
        classic_columns: true,
        ..TargetView::default()
    };
    let frame = |n: usize, pad| shown(&format!("BTN_TARGET{n}"), &enemy, pad);
    let icon = |n: usize| shown(&format!("LBL_TARGET{n}"), &enemy, false);
    assert!((0..3).all(|n| !frame(n, false).hidden), "three frames");
    assert!(frame(1, false).look.faded && !frame(2, false).look.faded);
    assert!(
        (0..3).all(|n| !frame(n, false).look.dimmed),
        "no grey frame"
    );
    assert!(
        (0..3).all(|n| !frame(n, false).look.own_art),
        "target columns share the HUD skin palette"
    );
    assert!(icon(1).hidden, "the empty column has no icon");
    assert_eq!(icon(2).fill.as_deref(), Some("i_fraggren"));
    assert_eq!(
        icon(2).text.as_deref(),
        Some(&b"3"[..]),
        "the grenades' stack"
    );
    assert!(
        !frame(0, false).selected,
        "no column stays highlighted with a mouse"
    );
    assert!(
        frame(0, true).selected,
        "a gamepad player's column stays highlighted"
    );
}

/// The reticle point is the creature's `head_g`, then the head model's,
/// then `rootdummy` (R1). Needs `--features rig`.
#[cfg(feature = "rig")]
#[test]
fn the_reticle_point_follows_kotors_nodes() {
    approved_tests::init_stage_plugins();
    let checks = kjk_game::target_view::reticle_node_probes();
    for (name, result) in &checks {
        assert!(result.is_ok(), "{name}: {result:?}");
    }
    assert!(!checks.is_empty());
}

/// K1 lets the player open a container in combat, and so does kjk (R13).
/// A stunned hostile soldier keeps the party in combat while the player's
/// character opens a container and takes its grenade.
#[test]
fn a_container_opens_in_combat() {
    approved_tests::init_stage_plugins();
    let checks = sim_probes::containers::probes();
    let (_, result) = (checks.iter())
        .find(|(name, _)| *name == "opens_in_combat")
        .expect("the container probes have the case opens_in_combat");
    assert!(result.is_ok(), "{result:?}");
}

/// K1 sizes the target's name bar to its name (R6). The name's backing
/// takes the name's size. The vitality bar stays 1 layout pixel under the
/// name, and the action columns stay 9 pixels under it, which are the gaps
/// of the layout. A block with no action ends at the vitality bar, and its
/// bottom stands 32 pixels over the target's menu point.
#[test]
fn the_name_bar_fits_its_name() {
    approved_tests::init_stage_plugins();
    let control = |tag: &str, top: i32, height: i32| Control {
        tag: tag.into(),
        extent: Rect {
            left: 0,
            top,
            width: 200,
            height,
        },
        ..Control::default()
    };
    let gui = Gui {
        extent: Rect {
            left: 0,
            top: 0,
            width: 800,
            height: 600,
        },
        controls: vec![
            control("LBL_NAMEBG", 0, 26),
            control("LBL_NAME", 0, 26),
            control("LBL_HEALTHBG", 27, 6),
            control("PB_HEALTH", 27, 6),
            control("BTN_TARGET0", 35, 60),
            control("LBL_TARGET0", 40, 33),
        ],
        tag: "probe".into(),
        border: None,
        color: None,
        alpha: None,
        unread: Vec::new(),
    };
    let top = |gui: &Gui, tag: &str| gui.find(tag).map(|control| control.extent.top);
    // One line of words, then two lines.
    for height in [10, 20] {
        let mut fitted = gui.clone();
        fit_name(&mut fitted, height);
        let name = fitted.find("LBL_NAME").map(|control| control.extent);
        assert_eq!(name.map(|name| name.height), Some(height));
        assert_eq!(fitted.find("LBL_NAMEBG").map(|c| c.extent), name);
        assert_eq!(top(&fitted, "PB_HEALTH"), Some(height + 1));
        assert_eq!(top(&fitted, "LBL_HEALTHBG"), Some(height + 1));
        assert_eq!(top(&fitted, "BTN_TARGET0"), Some(height + 9));
        assert_eq!(top(&fitted, "LBL_TARGET0"), Some(height + 14));
    }
    let door = TargetView {
        name: b"Door".to_vec(),
        point: Some(TargetPoint {
            at: [0.5, 0.5],
            behind: false,
        }),
        ..TargetView::default()
    };
    let mut fitted = gui.clone();
    fit_name(&mut fitted, 10);
    floated(&mut fitted, &door, 1.0, &mut FloatHold::default());
    let bar = fitted
        .find("PB_HEALTH")
        .map(|c| c.extent.top + c.extent.height);
    assert_eq!(bar, Some(300 - 32));
}

/// The UI probe `name` passes.
fn ui_probe(name: &str) {
    let checks = ui_probes::all();
    let check = (checks.iter())
        .find(|check| check.name == name)
        .unwrap_or_else(|| panic!("the UI probes have the case {name}"));
    assert!(check.ok, "{name}: {}", check.detail);
}

/// K1's container screen moves the pointer to the middle of its item list
/// when it opens, and puts the pointer back when it closes (R3). The game
/// finds that middle in window pixels.
#[test]
fn the_container_screen_finds_its_item_list() {
    approved_tests::init_stage_plugins();
    ui_probe("container_list_middle");
}

/// In K1 the Classic mode draws the target menu's columns with K1's own
/// frames, whose highlight edge is K1's yellow. An empty column is drawn at
/// half opacity and not in grey (R22).
#[test]
fn the_target_columns_have_k1s_frames() {
    approved_tests::init_stage_plugins();
    ui_probe("target_column_frames");
}
