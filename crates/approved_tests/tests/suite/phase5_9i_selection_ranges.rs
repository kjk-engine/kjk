//! Phase I: KOTOR 1 and KOTOR 2 (TSL) Classic selection rules (S1–S5).
//!
//! Verifies the full selection range table across both games and all six
//! selectable object kinds (hostile creature, hostile placeable, door,
//! container, friendly character, and detected mine) at 9 m, 11 m, 29 m, and
//! 31 m (plus the exact 10 m and 30 m strict-less-than boundaries):
//!
//! - S1: Kept selection and automatic front-cone pick (30 m for all objects in
//!   K1; 30 m for hostile creatures and hostile placeables and 10 m for all
//!   other objects in TSL; strict `<`).
//! - S2: Mouse hover range across the ground (height excluded) using the S1
//!   ranges, verified both on the host helpers and through the compiled
//!   `kotor_classic_rtwp_view.wasm` module.
//! - S3: `Q` and `E` target cycling — hostile creatures only in combat, every
//!   object in the passive selection list outside combat, using S1 ranges.
//! - S4: TSL selection clear after 0.5 s of sustained direct movement at or
//!   above 0.25 m/s out of combat (never in K1 or in combat).
//! - S5: Mine Sighted range — 30 m in K1 and 10 m in TSL, verified through the
//!   compiled `kotor_classic_rtwp_view.wasm` and `kotor_classic_rtwp.wasm`
//!   modules.

use session::view_rig::{
    Selectable, SelectionFrame, SelectionMemory, classic_select, cycle_classic_targets,
    ground_distance_m, in_selection_range, selection_range_m,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ObjectKindRow {
    HostileCreature,
    HostilePlaceable,
    Door,
    Container,
    FriendlyCharacter,
    Mine,
}

impl ObjectKindRow {
    const ALL: [Self; 6] = [
        Self::HostileCreature,
        Self::HostilePlaceable,
        Self::Door,
        Self::Container,
        Self::FriendlyCharacter,
        Self::Mine,
    ];

    /// Marked hostile objects (hostile creatures and hostile placeables) use
    /// the 30 m range in both games; all other kinds use 30 m in K1 and 10 m
    /// in TSL.
    const fn marked(self) -> bool {
        matches!(self, Self::HostileCreature | Self::HostilePlaceable)
    }

    const fn creature(self) -> bool {
        matches!(self, Self::HostileCreature | Self::FriendlyCharacter)
    }

    const fn name(self) -> &'static str {
        match self {
            Self::HostileCreature => "hostile creature",
            Self::HostilePlaceable => "hostile placeable",
            Self::Door => "door",
            Self::Container => "container",
            Self::FriendlyCharacter => "friendly character",
            Self::Mine => "mine",
        }
    }
}

/// Builds a `Selectable` entry when `away_m` lies within the game's S1 range.
fn build_near(
    tsl: bool,
    kind: ObjectKindRow,
    id: u32,
    away_m: f32,
    in_cone: bool,
) -> Vec<Selectable> {
    if !in_selection_range(tsl, kind.marked(), away_m) {
        return Vec::new();
    }
    vec![Selectable {
        id,
        angle_deg: if in_cone { 0.0 } else { 180.0 },
        away_m,
        in_cone,
        hostile: kind.marked(),
        creature: kind.creature(),
    }]
}

#[test]
fn selection_ranges_table_k1_and_tsl() {
    // Rulebook values match K1 (30 / 30) and TSL (30 / 10).
    assert_eq!(
        selection_range_m(false, true),
        rules::targeting::classic::KEEP_HOSTILE_M
    );
    assert_eq!(
        selection_range_m(false, false),
        rules::targeting::classic::KEEP_OTHER_M
    );
    assert_eq!(
        selection_range_m(true, true),
        rules::targeting::classic::KEEP_HOSTILE_M
    );
    assert_eq!(
        selection_range_m(true, false),
        rules::targeting::classic::KEEP_OTHER_M_TSL
    );

    const DISTANCES: [f32; 4] = [9.0, 11.0, 29.0, 31.0];
    const OBJ_ID: u32 = 42;

    // One table with a row per (game, object kind):
    // [9 m, 11 m, 29 m, 31 m] expected in-range flags.
    let rows: [(&str, bool, ObjectKindRow, [bool; 4]); 12] = [
        // KOTOR 1: 30 m for every kind.
        (
            "K1",
            false,
            ObjectKindRow::HostileCreature,
            [true, true, true, false],
        ),
        (
            "K1",
            false,
            ObjectKindRow::HostilePlaceable,
            [true, true, true, false],
        ),
        ("K1", false, ObjectKindRow::Door, [true, true, true, false]),
        (
            "K1",
            false,
            ObjectKindRow::Container,
            [true, true, true, false],
        ),
        (
            "K1",
            false,
            ObjectKindRow::FriendlyCharacter,
            [true, true, true, false],
        ),
        ("K1", false, ObjectKindRow::Mine, [true, true, true, false]),
        // KOTOR 2 (TSL): 30 m for hostile creature & hostile placeable, 10 m for all other kinds.
        (
            "TSL",
            true,
            ObjectKindRow::HostileCreature,
            [true, true, true, false],
        ),
        (
            "TSL",
            true,
            ObjectKindRow::HostilePlaceable,
            [true, true, true, false],
        ),
        (
            "TSL",
            true,
            ObjectKindRow::Door,
            [true, false, false, false],
        ),
        (
            "TSL",
            true,
            ObjectKindRow::Container,
            [true, false, false, false],
        ),
        (
            "TSL",
            true,
            ObjectKindRow::FriendlyCharacter,
            [true, false, false, false],
        ),
        (
            "TSL",
            true,
            ObjectKindRow::Mine,
            [true, false, false, false],
        ),
    ];

    for (game, tsl, kind, expected) in rows {
        // Strict `<` boundary check: an object at exact range (10 m / 30 m) is excluded.
        let boundary = selection_range_m(tsl, kind.marked());
        assert!(
            !in_selection_range(tsl, kind.marked(), boundary),
            "{game} {} exactly at {boundary} m must be excluded",
            kind.name()
        );

        for (dist, want_in_range) in DISTANCES.into_iter().zip(expected) {
            let label = format!("{game} {} at {dist} m", kind.name());
            let want_id = want_in_range.then_some(OBJ_ID);

            // 1. Kept selection (behind character so only keeping preserves it).
            let near_behind = build_near(tsl, kind, OBJ_ID, dist, false);
            let mut mem = SelectionMemory::default();
            let kept = classic_select(
                &mut mem,
                SelectionFrame {
                    near: &near_behind,
                    current: Some(OBJ_ID),
                    current_down: false,
                    in_combat: false,
                    now_ms: 1000,
                },
                |_| true,
            );
            assert_eq!(kept, want_id, "{label}: kept selection");

            // 2. Automatic front-cone pick (no prior selection).
            let near_ahead = build_near(tsl, kind, OBJ_ID, dist, true);
            let mut mem = SelectionMemory::default();
            let auto_pick = classic_select(
                &mut mem,
                SelectionFrame {
                    near: &near_ahead,
                    current: None,
                    current_down: false,
                    in_combat: false,
                    now_ms: 1000,
                },
                |_| true,
            );
            assert_eq!(auto_pick, want_id, "{label}: automatic pick");

            // 3. Hover range measured across the ground (12 m height difference ignored).
            let ground_dist = ground_distance_m([0.0, 0.0, 0.0], [dist, 0.0, 12.0]);
            assert_eq!(
                in_selection_range(tsl, kind.marked(), ground_dist),
                want_in_range,
                "{label}: hover across ground"
            );

            // 4. Q and E out of combat: every object in the passive selection list.
            assert_eq!(
                cycle_classic_targets(&near_behind, false, None, 1, |_| true),
                want_id,
                "{label}: E out of combat"
            );
            assert_eq!(
                cycle_classic_targets(&near_behind, false, None, -1, |_| true),
                want_id,
                "{label}: Q out of combat"
            );

            // 5. Q and E in combat: hostile creatures in sight only.
            let want_combat =
                (want_in_range && kind == ObjectKindRow::HostileCreature).then_some(OBJ_ID);
            assert_eq!(
                cycle_classic_targets(&near_behind, true, None, 1, |_| true),
                want_combat,
                "{label}: E in combat"
            );
            assert_eq!(
                cycle_classic_targets(&near_behind, true, None, -1, |_| true),
                want_combat,
                "{label}: Q in combat"
            );
        }
    }

    // Q and E out of combat step through mixed object kinds in distance order,
    // while in combat they skip doors, containers, friendly characters, mines,
    // and hostile placeables and step only through hostile creatures.
    let mixed: Vec<Selectable> = ObjectKindRow::ALL
        .into_iter()
        .enumerate()
        .map(|(i, kind)| Selectable {
            id: (i as u32) + 10,
            angle_deg: 0.0,
            away_m: 3.0 + i as f32,
            in_cone: true,
            hostile: kind.marked(),
            creature: kind.creature(),
        })
        .collect();
    assert_eq!(
        cycle_classic_targets(&mixed, false, Some(10), 1, |_| true),
        Some(11)
    );
    assert_eq!(
        cycle_classic_targets(&mixed, false, Some(11), 1, |_| true),
        Some(12)
    );
    assert_eq!(
        cycle_classic_targets(&mixed, false, Some(15), 1, |_| true),
        Some(10)
    );
    assert_eq!(
        cycle_classic_targets(&mixed, false, Some(10), -1, |_| true),
        Some(15)
    );
    assert_eq!(
        cycle_classic_targets(&mixed, true, None, 1, |_| true),
        Some(10)
    );
    assert_eq!(
        cycle_classic_targets(&mixed, true, Some(10), 1, |_| true),
        Some(10)
    );
}

#[test]
fn tsl_clear_selection_while_moving() {
    let behind = Selectable {
        id: 1,
        angle_deg: 180.0,
        away_m: 8.0,
        in_cone: false,
        hostile: false,
        creature: false,
    };
    let ahead = Selectable {
        id: 2,
        angle_deg: 0.0,
        away_m: 6.0,
        in_cone: true,
        hostile: false,
        creature: false,
    };
    let min_speed = rules::targeting::classic::MOVE_CLEAR_SPEED_TSL;
    let delay_ms = rules::targeting::classic::MOVE_CLEAR_MS_TSL;

    // Row 1: TSL out of combat clears the selection after 0.5 s at >= 0.25 m/s,
    // then passive selection picks the nearest object in the front cone (or None).
    {
        let mut mem = SelectionMemory::default();
        let mut current = Some(1);
        for (now_ms, speed, want) in [
            (1000, min_speed, Some(1)),
            (1000 + delay_ms - 1, min_speed, Some(1)),
            // Reaches 500 ms: behind selection is cleared, nothing in cone -> None.
            (1000 + delay_ms, min_speed, None),
        ] {
            current = mem.clear_on_move(true, false, speed, now_ms, current);
            current = classic_select(
                &mut mem,
                SelectionFrame {
                    near: &[behind],
                    current,
                    current_down: false,
                    in_combat: false,
                    now_ms,
                },
                |_| true,
            );
            assert_eq!(
                current, want,
                "TSL moving clear (empty front cone) at {now_ms} ms"
            );
        }

        // With an object ahead in the front cone, clearing the behind selection
        // causes passive selection to pick the object in front.
        let mut mem = SelectionMemory::default();
        let mut current = Some(1);
        for (now_ms, want) in [(2000, Some(1)), (2000 + delay_ms, Some(2))] {
            current = mem.clear_on_move(true, false, 1.5, now_ms, current);
            current = classic_select(
                &mut mem,
                SelectionFrame {
                    near: &[behind, ahead],
                    current,
                    current_down: false,
                    in_combat: false,
                    now_ms,
                },
                |_| true,
            );
            assert_eq!(
                current, want,
                "TSL moving re-pick from front cone at {now_ms} ms"
            );
        }

        // Below 0.25 m/s never clears, and slowing down resets the timer.
        let mut mem = SelectionMemory::default();
        let mut current = Some(1);
        for (now_ms, speed) in [
            (3000, min_speed - 0.01),
            (3000 + delay_ms + 500, min_speed - 0.01),
            (4000, 1.0),
            (4000 + delay_ms - 100, 1.0),
            (4000 + delay_ms - 50, 0.0), // stop resets timer
            (4000 + delay_ms + 100, 1.0),
        ] {
            current = mem.clear_on_move(true, false, speed, now_ms, current);
            assert_eq!(
                current,
                Some(1),
                "slow or interrupted move keeps selection at {now_ms} ms"
            );
        }
    }

    // Row 2: K1 out of combat and TSL in combat never clear the selection on move.
    for (label, tsl, in_combat) in [
        ("K1 out of combat", false, false),
        ("TSL in combat", true, true),
    ] {
        let mut mem = SelectionMemory::default();
        let mut current = Some(1);
        for now_ms in [1000, 1250, 1500, 2500] {
            current = mem.clear_on_move(tsl, in_combat, 3.0, now_ms, current);
            current = classic_select(
                &mut mem,
                SelectionFrame {
                    near: &[behind],
                    current,
                    current_down: false,
                    in_combat,
                    now_ms,
                },
                |_| true,
            );
            assert_eq!(
                current,
                Some(1),
                "{label} must keep selection at {now_ms} ms"
            );
        }
    }
}

#[cfg(all(feature = "wasm", feature = "script-mods"))]
use crate::classic_mock;

#[cfg(all(feature = "wasm", feature = "script-mods"))]
mod wasm_checks {
    use super::classic_mock::*;
    use super::*;

    fn make_hud(tsl: bool) -> Vec<u8> {
        let mut b = [0u8; 32];
        b[0] = 1;
        if tsl {
            b[1] = 1 << 2;
        }
        b.to_vec()
    }

    fn pick_for(kind: ObjectKindRow, id: u32, pos: [f32; 3]) -> WorldPickResult {
        let (hit_kind, object_kind, flags) = match kind {
            ObjectKindRow::HostileCreature => (
                pick_kind::ACTOR,
                pick_object_kind::CREATURE,
                pick_flags::HOSTILE,
            ),
            ObjectKindRow::HostilePlaceable => (
                pick_kind::PLACEABLE,
                pick_object_kind::PLACEABLE,
                pick_flags::HOSTILE,
            ),
            ObjectKindRow::Door => (pick_kind::DOOR, pick_object_kind::DOOR, pick_flags::USABLE),
            ObjectKindRow::Container => (
                pick_kind::PLACEABLE,
                pick_object_kind::PLACEABLE,
                pick_flags::USABLE,
            ),
            ObjectKindRow::FriendlyCharacter => (
                pick_kind::ACTOR,
                pick_object_kind::CREATURE,
                pick_flags::TALKABLE,
            ),
            ObjectKindRow::Mine => (
                pick_kind::MINE,
                pick_object_kind::TRIGGER,
                pick_flags::HOSTILE,
            ),
        };
        WorldPickResult {
            hit_kind,
            entity_id: id,
            object_kind,
            flags,
            world_pos: pos,
            menu_pos: pos,
            distance_m: pos[0],
            walkable: 0,
        }
    }

    #[test]
    fn view_wasm_hover_and_mine_sighted_ranges_k1_and_tsl() {
        let Some(art) = built() else { return };
        let step_view = |view: &mut ViewGuest, input: ViewFrameInput| -> ViewFrameOutput {
            match view.step(Arc::new(input)) {
                ViewStepResult::Ok(o) => o,
                ViewStepResult::Fault(f) => panic!("view fault: {f}"),
                ViewStepResult::Disabled => panic!("view disabled"),
            }
        };
        let projector: wasm_host::ScreenProjector = Arc::new(|_pt: [f32; 3]| {
            Some(ViewScreenPoint {
                x: 640.0,
                y: 360.0,
                nx: 0.5,
                ny: 0.5,
                depth: 5.0,
                flags: screen_flags::IN_FRONT | screen_flags::ON_SCREEN,
            })
        });

        const DISTANCES: [f32; 4] = [9.0, 11.0, 29.0, 31.0];
        let mut tick = 1u64;

        for (game, tsl) in [("K1", false), ("TSL", true)] {
            for kind in ObjectKindRow::ALL {
                for dist in DISTANCES {
                    let mut view = load_view_guest(art);

                    let want = in_selection_range(tsl, kind.marked(), dist);
                    // Put the object 12 m higher to confirm hover distance is
                    // measured across the ground (height excluded).
                    let target_pos = [dist, 0.0, 12.0];
                    let target_id = 50;
                    let pick = pick_for(kind, target_id, target_pos);
                    let entities = vec![
                        ViewEntity {
                            id: 1,
                            flags: entity_flags::FIGHTER
                                | entity_flags::ALIVE
                                | entity_flags::PARTY,
                            pos: [0.0, 0.0, 0.0],
                            hp: 1000,
                            max_hp: 1000,
                            ..Default::default()
                        },
                        ViewEntity {
                            id: target_id,
                            flags: if kind.creature() {
                                entity_flags::FIGHTER
                                    | entity_flags::ALIVE
                                    | if kind.marked() {
                                        entity_flags::HOSTILE
                                    } else {
                                        0
                                    }
                            } else {
                                0
                            },
                            pos: target_pos,
                            ..Default::default()
                        },
                    ];

                    let mut input = ViewFrameInput {
                        sim_tick: tick,
                        info: ViewFrameInfo {
                            view_ms: 1000,
                            own_entity: 1,
                            target_entity: NO_ID,
                            entity_count: entities.len() as u32,
                            flags: frame_flags::MODE_ACTIVE
                                | if tsl { frame_flags::TSL } else { 0 },
                            ..Default::default()
                        },
                        entities,
                        view_inputs: ViewInputState {
                            camera_pos: [-5.0, 0.0, 2.0],
                            ..Default::default()
                        },
                        components: BTreeMap::from([(
                            format!("{MOD_ID}:rtwp_hud_sync"),
                            vec![(1, make_hud(tsl))],
                        )]),
                        world_picker: Some(Arc::new(move |_: f32, _: f32, _: f32| pick)),
                        projector: Some(projector.clone()),
                        mode_active_mods: BTreeSet::from([MOD_ID.to_string()]),
                        ..Default::default()
                    };
                    input.pointer.flags = pointer_flags::IN_WINDOW;
                    tick += 1;

                    let out = step_view(&mut view, input);
                    let reticle_visible = matches!(
                        out.bus_writes.get("reticle"),
                        Some(ViewBusValue::Vec2 { visible: true, .. })
                    );
                    assert_eq!(
                        reticle_visible,
                        want,
                        "{game} {} at {dist} m: hover reticle visibility",
                        kind.name()
                    );
                    let want_cursor = if want {
                        cursor_icon::SELECT
                    } else {
                        cursor_icon::DEFAULT
                    };
                    assert_eq!(
                        out.cursor.as_ref().and_then(|c| c.icon.as_deref()),
                        Some(want_cursor),
                        "{game} {} at {dist} m: cursor icon",
                        kind.name()
                    );
                    if kind == ObjectKindRow::Mine {
                        let sent_mine_sighted =
                            out.actions.iter().any(|a| a.input_id == "mine_sighted");
                        assert_eq!(
                            sent_mine_sighted, want,
                            "{game} mine at {dist} m: view mine_sighted action"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn sim_wasm_mine_sighted_range_k1_and_tsl() {
        let Some(art) = built() else { return };

        let cases: [(&str, u8, f32, bool); 10] = [
            ("K1", K1, 9.0, true),
            ("K1", K1, 11.0, true),
            ("K1", K1, 29.0, true),
            ("K1", K1, 30.0, false),
            ("K1", K1, 31.0, false),
            ("TSL", TSL, 9.0, true),
            ("TSL", TSL, 10.0, false),
            ("TSL", TSL, 11.0, false),
            ("TSL", TSL, 29.0, false),
            ("TSL", TSL, 31.0, false),
        ];

        for (label, game, dist_m, want_pause) in cases {
            let mut guest = load_sim_guest(art);
            let mut host = MockSimHost::new();
            host.actors
                .insert(1, fighter(1, true, [0.0, 0.0, 0.0], melee_weapon(false)));
            // Place a mine entity at `dist_m` so `distance_m(1, 77)` returns `dist_m`.
            let mut mine = fighter(77, false, [dist_m, 0.0, 0.0], melee_weapon(false));
            mine.side = 0; // non-combatant trigger entity
            host.actors.insert(77, mine);
            host.activate_mode(&mut guest, game, 1000);
            host.cmds.clear();

            host.action(&mut guest, 1, NO_ID, TAG_MINE_SIGHTED, &77u32.to_le_bytes());
            let paused_for_mine = host.pauses().iter().any(|p| p.reason_tag == 3);
            assert_eq!(
                paused_for_mine, want_pause,
                "{label} mine_sighted at {dist_m} m"
            );
        }
    }
}
