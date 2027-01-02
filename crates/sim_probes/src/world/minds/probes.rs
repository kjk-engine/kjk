//! The probes of `minds` (`kjk sim probes`): a mind fighting in place keeps
//! to the navigation mesh (`on_the_mesh`), and a scene's fighter stops where
//! its blows land (`scene_stop`).

use collision::UNIT;

use super::{on_the_mesh, scene_stop};
use crate::combat::mind;
use crate::motion::{MotionState, SOLE_Z};

/// A body 0.3 m inside the east edge of a 4 m square of mesh, its steps
/// each way: one off the edge is not taken, one along it or back in is,
/// and one standing off the mesh moves as it would.
pub fn probes() -> crate::probe::Checks {
    let corner = |x: f32, y: f32| [x, y, 0.0];
    let floor = [
        corner(0.0, 0.0),
        corner(4.0, 0.0),
        corner(4.0, 4.0),
        corner(0.0, 4.0),
    ];
    let nav = collision::nav::NavMesh::build(
        &[
            [floor[0], floor[1], floor[2]],
            [floor[0], floor[2], floor[3]],
        ],
        crate::walk::CLEARANCE * UNIT,
    );
    let level = crate::determinism::proving_ground().with_nav(nav);
    let cases = [
        Step::new("mind_stops_at_a_ledge_ahead", 3.7, 0.0, (127, 0), false),
        Step::new("mind_steps_back_from_a_ledge", 3.7, 180.0, (127, 0), true),
        Step::new("mind_strafes_not_off_a_ledge", 3.7, 90.0, (0, 100), false),
        Step::new("mind_strafes_along_a_ledge", 3.7, 0.0, (0, 100), true),
        Step::new(
            "mind_off_the_mesh_moves_as_it_would",
            6.0,
            0.0,
            (127, 0),
            true,
        ),
    ];
    cases
        .into_iter()
        .map(|step| {
            // Standing on the square's floor, halfway up it.
            let origin = [step.x / UNIT, 2.0 / UNIT, -SOLE_Z];
            let ps = MotionState::standing(origin, step.yaw);
            let (forward, right) = step.keys;
            let command = crate::input::Command {
                forward,
                right,
                ..mind::looking(&ps, 0.0, step.yaw)
            };
            let kept = on_the_mesh(&level, &ps, command, &rules::DEFAULTS);
            let moved = kept.forward != 0 || kept.right != 0;
            let detail = format!(
                "at x {:.1} m facing {}°, forward {forward} right {right}: kept forward {} right {}",
                step.x, step.yaw, kept.forward, kept.right
            );
            let result = if moved == step.moves {
                Ok(detail)
            } else {
                Err(detail)
            };
            (step.name, result)
        })
        .chain(stops())
        .chain([
            ("leash_holds_on_its_edge", leash_holds_on_its_edge()),
            (
                "gunner_reposition_when_doorframe_blocks_muzzle",
                gunner_reposition_when_doorframe_blocks_muzzle(),
            ),
            (
                "gunner_spot_fallback_when_target_near_doorway",
                gunner_spot_fallback_when_target_near_doorway(),
            ),
            ("rancor_small_reach_is_capped", rancor_small_reach_is_capped()),
            (
                "beast_strike_requires_facing_arc",
                beast_strike_requires_facing_arc(),
            ),
            (
                "mind_ignores_hidden_and_invisible_foes",
                mind_ignores_hidden_and_invisible_foes(),
            ),
            (
                "mind_grabs_past_no_ready_blade",
                mind_grabs_past_no_ready_blade(),
            ),
        ])
        .collect()
}

/// A companion with a foe in sight stands 1 unit past its leash, then 1
/// unit inside it, step after step, as Bao-Dur and Kreia stood by the
/// building at Telos's Czerka site. Its task is chosen as `think` chooses
/// it: back to its leader when leashed, else at its foe. Once it turns back,
/// it keeps going back on every step, and never turns to its foe again
/// there.
fn leash_holds_on_its_edge() -> Result<String, String> {
    use crate::combat::ai::{self, Task};
    let mut task = Task::Engage;
    let mut tasks = Vec::new();
    for step in 0..8 {
        let distance = ai::LEASH + if step % 2 == 0 { 1.0 } else { -1.0 };
        task = if ai::leashed(task, distance) {
            Task::Follow
        } else {
            Task::Engage
        };
        tasks.push(task);
    }
    let detail = format!("the tasks step by step {tasks:?}");
    if tasks.iter().all(|task| *task == Task::Follow) {
        Ok(detail)
    } else {
        Err(detail)
    }
}

/// Beasts of K1's `appearance.2da` (personal space and `hitdist`,
/// metres), each standing where a scene's fight stops it, facing its foe:
/// there it attacks.
fn stops() -> Vec<(&'static str, Result<String, String>)> {
    // Each beast's personal space and `hitdist` (metres), at a humanoid
    // (personal space 0.35 m); a katarn stops outside both personal spaces.
    let humanoid = 0.35;
    let beasts = [
        ("scene_stop_rakghoul_strikes", 0.35, 1.0, None),
        ("scene_stop_gamorrean_strikes", 0.4, 1.0, None),
        ("scene_stop_kath_hound_strikes", 0.6, 1.0, None),
        (
            "scene_stop_katarn_keeps_its_space",
            1.3,
            1.0,
            Some(1.3 + humanoid),
        ),
    ];
    beasts
        .into_iter()
        .map(|(name, space, hit_distance, kept)| {
            let strike = crate::module::Strike {
                hit_distance,
                ..crate::module::Strike::BLANK
            };
            let close = mind::Attack::Blow(crate::world::strikes::strike_reach(&strike, space));
            let stop = scene_stop(close, true, space + humanoid);
            let me = MotionState::standing([0.0, 0.0, -SOLE_Z], 0.0);
            let foe = MotionState::standing([stop, 0.0, -SOLE_Z], 180.0);
            let at = mind::look_at(&foe, close);
            let command = mind::engage(
                crate::snapshot::SimId(1),
                &me,
                mind::eye(&me),
                at,
                close,
                0,
                true,
            );
            let detail = format!(
                "stops {:.2} m from its foe, its blow {:.2} m: buttons {:#x}",
                stop * UNIT,
                match close {
                    mind::Attack::Blow(reach) => reach * UNIT,
                    _ => 0.0,
                },
                command.buttons
            );
            let attacks = command.buttons & crate::input::buttons::ATTACK != 0;
            let apart = kept.is_none_or(|kept: f32| stop * UNIT >= kept - 0.001);
            (
                name,
                if attacks && apart {
                    Ok(detail)
                } else {
                    Err(detail)
                },
            )
        })
        .collect()
}

/// A step of the probe: a body at `x` metres facing `yaw` pressing `keys`
/// (forward, right), and whether it should move.
struct Step {
    name: &'static str,
    x: f32,
    yaw: f32,
    keys: (i8, i8),
    moves: bool,
}

impl Step {
    const fn new(name: &'static str, x: f32, yaw: f32, keys: (i8, i8), moves: bool) -> Step {
        Step {
            name,
            x,
            yaw,
            keys,
            moves,
        }
    }
}

/// Checks Dxun Mandalorian battle ring behavior:
/// 1. `GetFirstPC` / `GetNextPC` walks party companions so ring scripts
///    find and bench them before solo duels begin.
/// 2. A fighting mind inside a non-trap, non-exit `OnExit` trigger holding
///    both it and its target does not voluntarily walk or retreat out.
/// 3. External knockback velocity still pushes a fighter across the
///    trigger boundary and fires `OnExit`.
pub fn battle_ring_probes() -> crate::probe::Checks {
    use crate::action::{Action, Verb};
    use crate::combat::Sheet;
    use crate::combat::sheet::factions;
    use crate::module::{ObjectData, ObjectKind, Placement};
    use crate::notice::Notice;
    use crate::{Seat, StepReason, TickInput, WorldConfig};
    use fmt_odyssey::ncs::{Const, Op};
    use script_ncs::probes::Asm;

    let check = |ok: bool, what: String| if ok { Ok(what) } else { Err(what) };
    let floor_at = |[x, y]: [f32; 2]| crate::determinism::ground_point(x, y, 0.0);

    let next_pc = (|| -> Result<String, String> {
        let catalog = r#"
// 0
void SendMessageToPC(object oPlayer, string szMessage);
// 1
object GetFirstPC();
// 2
object GetNextPC();
// 3
string GetTag(object oObject);
// 4
int GetIsObjectValid(object oObject);
// 5
string IntToString(int nInteger);
// 6
object GetPartyMemberByIndex(int nIndex);
"#;
        let mut asm = Asm::default();
        // IntToString(GetIsObjectValid(GetFirstPC()))
        asm.op(Op::Action {
            routine: 1,
            args: 0,
        })
        .op(Op::Action {
            routine: 4,
            args: 1,
        })
        .op(Op::Action {
            routine: 5,
            args: 1,
        })
        .op(Op::Const(Const::Int(0)))
        .op(Op::Action {
            routine: 6,
            args: 1,
        })
        .op(Op::Action {
            routine: 0,
            args: 2,
        });
        // GetTag(GetNextPC()) x 2
        for _ in 0..2 {
            asm.op(Op::Action {
                routine: 2,
                args: 0,
            })
            .op(Op::Action {
                routine: 3,
                args: 1,
            })
            .op(Op::Const(Const::Int(0)))
            .op(Op::Action {
                routine: 6,
                args: 1,
            })
            .op(Op::Action {
                routine: 0,
                args: 2,
            });
        }
        // IntToString(GetIsObjectValid(GetNextPC())) -> "0"
        asm.op(Op::Action {
            routine: 2,
            args: 0,
        })
        .op(Op::Action {
            routine: 4,
            args: 1,
        })
        .op(Op::Action {
            routine: 5,
            args: 1,
        })
        .op(Op::Const(Const::Int(0)))
        .op(Op::Action {
            routine: 6,
            args: 1,
        })
        .op(Op::Action {
            routine: 0,
            args: 2,
        })
        .op(Op::Retn);

        let library = crate::probe::library(catalog, [("probe_pcs", asm.build())]);
        let ground = crate::determinism::proving_ground();
        let mut data = (**ground.module().ok_or("no module")?).clone();
        let comp_a = data.placements.len() as u32;
        data.placements.push(Placement::Own(ObjectData {
            kind: ObjectKind::Creature,
            tag: "comp_a".into(),
            ..ObjectData::unknown("comp_a", floor_at([-2.0, -1.0]), 0.0)
        }));
        let comp_b = data.placements.len() as u32;
        data.placements.push(Placement::Own(ObjectData {
            kind: ObjectKind::Creature,
            tag: "comp_b".into(),
            ..ObjectData::unknown("comp_b", floor_at([-2.0, 1.0]), 0.0)
        }));
        let panel_index = data.placements.len() as u32;
        data.placements.push(Placement::Own(ObjectData {
            kind: ObjectKind::Placeable,
            tag: "pc_panel".into(),
            useable: true,
            scripts: vec![("OnUsed".into(), "probe_pcs".into())],
            ..ObjectData::unknown("pc_panel", floor_at([-2.2, 0.0]), 0.0)
        }));
        let level = ground.with_module(data).with_scripts(library);
        let mut world = crate::world::SimWorld::new(
            WorldConfig {
                seed: 1,
                seats: 1,
                wanderers: 0,
                spawn: floor_at([-3.2, 0.0]),
                yaw: crate::determinism::TURN_DEGREES,
                sheet: Sheet::commoner(),
                guests: crate::Guests::Avatars,
            },
            level,
        )
        .map_err(|e| e.to_string())?;
        let snap = world.snapshot();
        let mut state = world.script_state().clone();
        for (npc, (index, tag)) in [(0u8, (comp_a, "comp_a")), (1, (comp_b, "comp_b"))] {
            let id = snap
                .entities
                .iter()
                .find(|e| e.kind == crate::Kind::Object(ObjectKind::Creature, index))
                .map(|e| e.id.0)
                .ok_or_else(|| format!("missing {tag}"))?;
            state.party.available.insert(
                npc,
                crate::script::party::Npc {
                    template: tag.into(),
                    object: None,
                    kept: None,
                    template_data: None,
                },
            );
            if !state.party.join(npc, id) {
                return Err(format!("could not join {tag}"));
            }
        }
        world.set_script_state(state);
        let mut input = TickInput::default();
        input.act(
            Seat(0),
            Action::Use {
                object: panel_index,
                verb: Verb::Use,
            },
        );
        crate::step(&mut world, 1, &input, 8, StepReason::Authority);
        let said: Vec<String> = world
            .take_notices()
            .into_iter()
            .filter_map(|(_, n)| match n {
                Notice::Said(s) => Some(s),
                _ => None,
            })
            .collect();
        check(
            said == ["1", "comp_a", "comp_b", "0"],
            format!("walked PCs: {said:?}"),
        )
    })();

    let ring_world = || -> Result<(crate::world::SimWorld, u32, ObjectData), String> {
        let catalog = r#"
// 0
void SendMessageToPC(object oPlayer, string szMessage);
// 1
object GetFirstPC();
// 2
void ActionAttack(object oAttackee, int bPassive=FALSE);
"#;
        let mut exit_asm = Asm::default();
        exit_asm
            .op(Op::Const(Const::String(b"exited".to_vec())))
            .op(Op::Action {
                routine: 1,
                args: 0,
            })
            .op(Op::Action {
                routine: 0,
                args: 2,
            })
            .op(Op::Retn);

        let mut attack_asm = Asm::default();
        attack_asm
            .op(Op::Const(Const::Int(0)))
            .op(Op::Action {
                routine: 1,
                args: 0,
            })
            .op(Op::Action {
                routine: 2,
                args: 2,
            })
            .op(Op::Retn);

        let library = crate::probe::library(
            catalog,
            [
                ("probe_exit", exit_asm.build()),
                ("probe_attack", attack_asm.build()),
            ],
        );
        let ground = crate::determinism::proving_ground();
        let mut data = (**ground.module().ok_or("no module")?).clone();
        let center = floor_at([-4.0, 0.0]);
        let rel = |x: f32, y: f32| {
            let p = floor_at([x, y]);
            [p[0] - center[0], p[1] - center[1], 0.0]
        };
        let ring = ObjectData {
            kind: ObjectKind::Trigger,
            tag: "tr_circle".into(),
            geometry: vec![
                rel(-5.5, -1.5),
                rel(-2.5, -1.5),
                rel(-2.5, 1.5),
                rel(-5.5, 1.5),
            ],
            scripts: vec![("ScriptOnExit".into(), "probe_exit".into())],
            ..ObjectData::unknown("tr_circle", center, 0.0)
        };
        data.placements.push(Placement::Own(ring.clone()));
        let duelist_index = data.placements.len() as u32;
        data.placements.push(Placement::Own(ObjectData {
            kind: ObjectKind::Creature,
            tag: "duelist".into(),
            sheet: Some(Sheet {
                faction: factions::HOSTILE_1,
                ..Sheet::dev_jedi()
            }),
            scripts: vec![
                ("ScriptSpawn".into(), "probe_attack".into()),
                ("ScriptEndRound".into(), "probe_attack".into()),
            ],
            ..ObjectData::unknown("duelist", floor_at([-2.9, 0.0]), 0.0)
        }));
        let level = ground.with_module(data).with_scripts(library);
        let world = crate::world::SimWorld::new(
            WorldConfig {
                seed: 1,
                seats: 1,
                wanderers: 0,
                spawn: floor_at([-4.2, 0.0]),
                yaw: crate::determinism::TURN_DEGREES,
                sheet: Sheet::dev_jedi(),
                guests: crate::Guests::Avatars,
            },
            level,
        )
        .map_err(|e| e.to_string())?;
        Ok((world, duelist_index, ring))
    };

    let stays_inside = (|| -> Result<String, String> {
        let (mut world, duelist_index, ring) = ring_world()?;
        let empty = TickInput::default();
        let mut exited = false;
        let mut last = None;
        for step in 1..=160u64 {
            let snap = crate::step(&mut world, step, &empty, 25, StepReason::Authority);
            exited |= world
                .take_notices()
                .iter()
                .any(|(_, n)| *n == Notice::Said("exited".into()));
            last = Some(snap);
        }
        let pos = last
            .and_then(|snap| {
                snap.entities
                    .iter()
                    .find(|e| e.kind == crate::Kind::Object(ObjectKind::Creature, duelist_index))
                    .map(|e| e.position)
            })
            .ok_or("duelist missing")?;
        let nav = world.level().nav().map(|nav| &**nav);
        let inside = ring.contains(pos, nav);
        check(
            !exited && inside,
            format!("exited={exited}, inside={inside}, pos={pos:?}"),
        )
    })();

    let knockback_exits = (|| -> Result<String, String> {
        let (mut world, duelist_index, _ring) = ring_world()?;
        let empty = TickInput::default();
        crate::step(&mut world, 1, &empty, 25, StepReason::Authority);
        let _ = world.take_notices();
        // Push the duelist across the east edge (-2.5) with external knockback velocity.
        let p0 = floor_at([0.0, 0.0]);
        let p1 = floor_at([1.0, 0.0]);
        let mut dir = [p1[0] - p0[0], p1[1] - p0[1], 0.0];
        crate::math::normalize(&mut dir);
        {
            let mut q = world
                .world
                .query::<(&super::super::Object, &mut super::super::Player)>();
            for (obj, mut player) in q.iter_mut(&mut world.world) {
                if obj.index == duelist_index {
                    player.0.velocity[0] = dir[0] * 600.0;
                    player.0.velocity[1] = dir[1] * 600.0;
                }
            }
        }
        let mut exited = false;
        for step in 2..=40u64 {
            crate::step(&mut world, step, &empty, 25, StepReason::Authority);
            exited |= world
                .take_notices()
                .iter()
                .any(|(_, n)| *n == Notice::Said("exited".into()));
        }
        check(exited, format!("exited={exited}"))
    })();

    vec![
        ("next_pc_walks_party_companions", next_pc),
        ("fighter_stays_inside_exit_trigger", stays_inside),
        ("knockback_still_pushes_out_of_ring", knockback_exits),
    ]
}

/// Two rooms (`y in 0..4` north, `y in -12..0` south, `x in -4..4`) joined by
/// a doorway (`x in 0..3`) with solid jambs at `y in -0.4..0.0`. Matches the
/// Endar Spire `end_door05` geometry where a right-handed gun muzzle clips the
/// west jamb when the shooter stands just inside the opening at `x = 0.05`.
fn doorway_level() -> crate::world::Level {
    use collision::{Contents, LevelBuilder, Tag};

    let cell = 0.5f32;
    let mut triangles = Vec::new();
    let nx = (8.0 / cell) as usize;
    let ny = (16.0 / cell) as usize;
    for i in 0..nx {
        for j in 0..ny {
            let cx = -4.0 + i as f32 * cell;
            let cy = -12.0 + j as f32 * cell;
            let a = [cx, cy, 0.0];
            let b = [cx + cell, cy, 0.0];
            let c = [cx + cell, cy + cell, 0.0];
            let d = [cx, cy + cell, 0.0];
            triangles.push([a, b, c]);
            triangles.push([a, c, d]);
        }
    }
    let mut builder = LevelBuilder::new();
    let solid = Tag::level(Contents::SOLID, 1);
    for &tri in &triangles {
        builder.triangle(tri, solid);
    }
    builder.aabb([-4.0, -0.4, 0.0], [0.0, 0.0, 3.0], solid);
    builder.aabb([3.0, -0.4, 0.0], [4.0, 0.0, 3.0], solid);
    let world_level = std::sync::Arc::new(builder.build());
    let mut nav = collision::nav::NavMesh::build(&triangles, crate::walk::CLEARANCE * UNIT);
    nav.mark(&world_level);
    crate::world::Level::new(
        "doorway_muzzle",
        world_level,
        std::sync::Arc::new(crate::motion::AnimTable::stand_in()),
    )
    .with_nav(nav)
}

fn seen_gun_target(id: u32, pos_m: [f32; 2], faction: u8) -> super::Seen {
    let origin = [pos_m[0] / UNIT, pos_m[1] / UNIT, -SOLE_Z];
    super::Seen {
        id: crate::snapshot::SimId(id),
        ps: MotionState::standing(origin, 90.0),
        faction,
        alive: true,
        downed: false,
        health: 1.0,
        boss: false,
        stunned: false,
        floored: false,
        hit_by: None,
        deaf: false,
        buff: None,
        pack: Default::default(),
        beast: false,
        droid: false,
        slowed: false,
        shielded: false,
        seat: None,
        party: false,
        target: None,
        stealth: None,
        hidden: false,
        invisible: false,
        still: true,
        size: 3,
        bulk: None,
        space: 0.35,
        sheet: crate::combat::Sheet::commoner(),
        arms: crate::combat::pace::Arms::Other,
        damage: 0,
        swinging: false,
        special: false,
        reeling: false,
        swing_bounced: false,
        blocking: false,
        tired: false,
        charging_at: None,
        shot_at: 0,
        used_at: [0; 5],
        hurt: false,
        parries: false,
    }
}

/// A bare-handed mind about to punch a hurt target grabs it instead
/// (`grab_if_hurt`), unless the target faces it with a ready blade
/// (`Seen::parries`). It still grabs such a target from behind.
fn mind_grabs_past_no_ready_blade() -> Result<String, String> {
    use crate::input::{Command, buttons, holds};
    let punch = Command {
        buttons: buttons::ATTACK,
        ..Command::default()
    };
    // The mind stands at the origin, the target 1 m east of it.
    let from = [0.0, 0.0, -SOLE_Z];
    let target = |yaw: f32, parries: bool| super::Seen {
        ps: MotionState::standing([1.0 / UNIT, 0.0, -SOLE_Z], yaw),
        hurt: true,
        parries,
        ..seen_gun_target(2, [1.0, 0.0], 1)
    };
    let cases = [
        ("bare hands", target(180.0, false), true),
        ("a ready blade facing the mind", target(180.0, true), false),
        ("a ready blade facing away", target(0.0, true), true),
    ];
    let seen: Vec<(&str, bool)> = (cases.iter())
        .map(|(what, target, _)| {
            let command = super::grab_if_hurt(punch, target, from, true);
            (*what, command.holds & holds::GRAB != 0)
        })
        .collect();
    let detail = format!("grabs {seen:?}");
    let right = (cases.iter().zip(&seen)).all(|((.., want), (_, grabs))| grabs == want);
    if right { Ok(detail) } else { Err(detail) }
}

/// `spots` never spots a creature hidden by `EnableRendering(FALSE)` or
/// `WillNotRender`. It spots an invisible creature only when the watcher sees
/// invisible creatures. Only True Seeing on worn items beats stealth mode. A
/// watcher that sees invisible creatures through an effect still has to pass
/// the spot check against a character in stealth mode.
fn mind_ignores_hidden_and_invisible_foes() -> Result<String, String> {
    let ps = MotionState::standing([0.0, 0.0, -SOLE_Z], 0.0);
    let plain = seen_gun_target(2, [3.0, 0.0], 1);
    let hidden = super::Seen {
        hidden: true,
        ..plain
    };
    let invisible = super::Seen {
        invisible: true,
        ..plain
    };
    let sneaking = super::Seen {
        stealth: Some(100),
        ..plain
    };
    let eyes = |true_seeing, sees_invisible| super::Eyes {
        awareness: 0,
        true_seeing,
        sees_invisible,
    };
    // Plain eyes, eyes that see invisible creatures through an effect, and
    // eyes with True Seeing on worn items.
    let (plain_eyes, effect, worn) = (eyes(false, false), eyes(false, true), eyes(true, true));
    let cases = [
        ("plain", plain, plain_eyes, true),
        ("hidden, true seeing", hidden, worn, false),
        ("invisible", invisible, plain_eyes, false),
        ("invisible, effect", invisible, effect, true),
        ("stealth, effect", sneaking, effect, false),
        ("stealth, true seeing", sneaking, worn, true),
    ];
    let wrong: Vec<String> = cases
        .iter()
        .filter_map(|(name, entry, eyes, wanted)| {
            let spotted = super::spots(&ps, *eyes, false, entry, &rules::DEFAULTS);
            (spotted != *wanted).then(|| format!("{name}: spots {spotted}"))
        })
        .collect();
    crate::probe::check(
        wrong.is_empty(),
        format!("{} cases, wrong: {wrong:?}", cases.len()),
    )
}

/// A gunner standing just inside a doorway opening (`x = 0.05 m, y = 0.40 m`)
/// can see the target chest from its eye, yet its right-hand repeater muzzle
/// sits behind the west jamb so every shot hits the wall. `shot_clear` detects
/// the blocked muzzle, `shoot` holds fire and picks a clear spot, and in a
/// full `SimWorld` NPC-vs-NPC `ActionAttack` fight (`duel = true`), the gunner
/// repositions (`still: scene`) and damages the target.
fn gunner_reposition_when_doorframe_blocks_muzzle() -> Result<String, String> {
    use crate::combat::Sheet;
    use crate::combat::sheet::{Blaster, Weapon, damage_types, factions, feats};
    use crate::module::{ObjectData, ObjectKind, Placement, Repute};
    use crate::{StepReason, TickInput, WorldConfig};
    use fmt_odyssey::ncs::{Const, Op};
    use script_ncs::probes::Asm;

    let level = doorway_level();
    let book = &rules::DEFAULTS;
    let ps = MotionState::standing([0.05 / UNIT, 0.40 / UNIT, -SOLE_Z], -90.0);
    let target_entry = seen_gun_target(2, [0.50, -9.50], factions::HOSTILE_1);
    let eye = mind::eye(&ps);
    let chest = target_entry.chest();

    let stage_plugins = crate::default_stage_plugins();
    let action_mind = sim_world::combat_stages(&stage_plugins)
        .find_map(|plugin| plugin.action_mind())
        .ok_or("no ActionMind stage plugin registered")?;
    let action_mind_probes = sim_world::combat_stages(&stage_plugins)
        .find_map(|plugin| plugin.action_mind_probes())
        .ok_or("no ActionMindProbes stage plugin registered")?;
    let doors = |_: u32| crate::snapshot::ObjectState::default();
    let nav = super::LevelMindNav {
        level: &level,
        states: None,
        doors: &doors,
        book,
    };
    let target_view = target_entry.target_view();

    let eye_sees = level.sees(None, eye, chest);
    let muzzle_clear = action_mind_probes.shot_clear(
        &nav,
        ps.origin,
        ps.eye_height,
        chest,
        Blaster::Repeater,
        false,
        book,
    );
    if !eye_sees || muzzle_clear {
        return Err(format!(
            "expected eye_sees=true and muzzle_clear=false at doorway, got eye_sees={eye_sees}, muzzle_clear={muzzle_clear}"
        ));
    }

    let mut gunner_mind = crate::combat::ai::Mind::default();
    let gun = sim_world::mind::GunSpec {
        reach: f32::MAX,
        blaster: Blaster::Repeater,
        pair: false,
        ally: false,
        still: false,
    };
    // Pick a think tick for SimId(1): (now + 53) % think_ms < 8.
    let think_ms = book.ai.tempo.think_ms;
    let now = think_ms - (53 % think_ms);
    let cmd = action_mind.shoot(
        &mut gunner_mind,
        crate::snapshot::SimId(1),
        &ps,
        &target_view,
        gun,
        now,
        8,
        &[],
        &nav,
        book,
    );
    let attacked_blocked = cmd.buttons & crate::input::buttons::ATTACK != 0;
    let Some(spot) = gunner_mind.troop.spot else {
        return Err("shoot did not choose a repositioning spot when muzzle was blocked".into());
    };
    let spot_clear = action_mind_probes.shot_clear(
        &nav,
        spot,
        ps.eye_height,
        chest,
        Blaster::Repeater,
        false,
        book,
    );
    if gunner_mind.troop.sees || attacked_blocked || !spot_clear {
        return Err(format!(
            "unit shoot check failed: sees={}, attacked={attacked_blocked}, spot_clear={spot_clear}",
            gunner_mind.troop.sees
        ));
    }

    // Full SimWorld NPC-vs-NPC ActionAttack fight exercising `duel = true` and `still: scene`.
    let catalog = r#"
// 0
object GetObjectByTag(string sTag, int nNth=0);
// 1
void ActionAttack(object oAttackee, int bPassive=FALSE);
"#;
    let mut attack_asm = Asm::default();
    attack_asm
        .op(Op::Const(Const::Int(0)))
        .op(Op::Const(Const::Int(0)))
        .op(Op::Const(Const::String(b"target".to_vec())))
        .op(Op::Action {
            routine: 0,
            args: 2,
        })
        .op(Op::Action {
            routine: 1,
            args: 2,
        })
        .op(Op::Retn);
    let library = crate::probe::library(catalog, [("probe_attack", attack_asm.build())]);
    let ground = crate::determinism::proving_ground();
    let mut data = (**ground.module().ok_or("no module")?).clone();
    data.placements.clear();
    data.repute = Repute::at_war([factions::FRIENDLY_1, factions::HOSTILE_1]);

    let repeater = Weapon::plain(
        23,
        1,
        10,
        (1, 2),
        damage_types::ENERGY,
        [
            feats::PROFICIENCY_HEAVY_WEAPONS,
            feats::WEAPON_FOCUS_HEAVY_WEAPONS,
            feats::WEAPON_SPEC_HEAVY_WEAPONS,
        ],
    );
    let gunner_index = data.placements.len() as u32;
    data.placements.push(Placement::Own(ObjectData {
        kind: ObjectKind::Creature,
        tag: "gunner".into(),
        sheet: Some(Sheet {
            bab: 12,
            faction: factions::FRIENDLY_1,
            feats: crate::combat::sheet::Rows::default().with(feats::PROFICIENCY_HEAVY_WEAPONS),
            weapons: [Some(repeater), None],
            ..Sheet::commoner()
        }),
        scripts: vec![
            ("ScriptSpawn".into(), "probe_attack".into()),
            ("ScriptEndRound".into(), "probe_attack".into()),
        ],
        ..ObjectData::unknown("gunner", [0.05, 0.40, 0.0], -90.0)
    }));
    let target_index = data.placements.len() as u32;
    data.placements.push(Placement::Own(ObjectData {
        kind: ObjectKind::Creature,
        tag: "target".into(),
        sheet: Some(Sheet {
            max_hp: 100,
            defence: 10,
            faction: factions::HOSTILE_1,
            ..Sheet::commoner()
        }),
        ..ObjectData::unknown("target", [0.50, -9.50, 0.0], 90.0)
    }));
    let world_level = level.with_module(data).with_scripts(library);
    let mut world = crate::world::SimWorld::new(
        WorldConfig {
            seed: 1,
            seats: 1,
            wanderers: 0,
            spawn: [-3.0, 3.0, 0.0],
            yaw: 0.0,
            sheet: Sheet::commoner(),
            guests: crate::Guests::Avatars,
        },
        world_level,
    )
    .map_err(|e| e.to_string())?;
    let empty = TickInput::default();
    let mut snap = world.snapshot();
    for step in 1..=600u64 {
        snap = crate::step(&mut world, step, &empty, 25, StepReason::Authority);
    }
    let gunner_pos = snap
        .entities
        .iter()
        .find(|e| e.kind == crate::Kind::Object(ObjectKind::Creature, gunner_index))
        .map(|e| e.position)
        .ok_or("gunner missing")?;
    let target_hp = snap
        .entities
        .iter()
        .find(|e| e.kind == crate::Kind::Object(ObjectKind::Creature, target_index))
        .and_then(|e| e.fighter.as_ref().map(|f| f.hp))
        .ok_or("target missing")?;
    let (dx, dy) = (gunner_pos[0] - 0.05, gunner_pos[1] - 0.40);
    let moved = (dx * dx + dy * dy).sqrt() > 0.20;
    if !moved || target_hp >= 100 * 100 {
        return Err(format!(
            "gunner did not clear doorframe and damage target: gunner_pos={gunner_pos:?}, target_hp={target_hp}"
        ));
    }
    Ok(format!(
        "gunner moved to ({:.2}, {:.2}), target hp {:.2}",
        gunner_pos[0],
        gunner_pos[1],
        target_hp as f32 / 100.0
    ))
}

/// When the target stands closer than `ai.gunners.spots.avoid`, `spot_for`
/// still returns an unobstructed, routable spot via the close sidestep
/// fallback instead of returning `None`.
fn gunner_spot_fallback_when_target_near_doorway() -> Result<String, String> {
    use crate::combat::sheet::{Blaster, factions};

    let level = doorway_level();
    let book = &rules::DEFAULTS;
    let ps = MotionState::standing([0.05 / UNIT, 0.40 / UNIT, -SOLE_Z], -90.0);
    let target_entry = seen_gun_target(2, [0.50, -3.40], factions::HOSTILE_1);
    let chest = target_entry.chest();
    let stage_plugins = crate::default_stage_plugins();
    let action_mind = sim_world::combat_stages(&stage_plugins)
        .find_map(|plugin| plugin.action_mind_probes())
        .ok_or("no ActionMindProbes stage plugin registered")?;
    let doors = |_: u32| crate::snapshot::ObjectState::default();
    let nav = super::LevelMindNav {
        level: &level,
        states: None,
        doors: &doors,
        book,
    };
    let target_view = target_entry.target_view();
    let clear = |at: crate::math::Vec3| {
        action_mind.shot_clear(
            &nav,
            at,
            ps.eye_height,
            chest,
            Blaster::Repeater,
            false,
            book,
        )
    };
    let Some(spot) = action_mind.spot_for(&nav, &ps, &target_view, &clear, &[], book) else {
        return Err("spot_for returned None when target was closer than avoid".into());
    };
    let has_clear = clear(spot);
    let has_route =
        crate::walk::route_ways_with_rules(&level, ps.origin, spot, &doors, book).is_some();
    if !has_clear || !has_route {
        return Err(format!(
            "fallback spot invalid: clear={has_clear}, route={has_route}, spot={spot:?}"
        ));
    }
    Ok(format!(
        "fallback spot ({:.2}, {:.2}) clear and routable",
        spot[0] * UNIT,
        spot[1] * UNIT
    ))
}

/// The probes of the enemy tactic hooks' view (`tactic_view`). The chooser
/// stands in the north room of `doorway_level`. Each case puts one
/// character somewhere and says whether the view lists it. A foe behind the
/// wall, a foe in stealth mode and a foe past the chooser's sight are left
/// out, and each is listed once the rule that leaves it out is relaxed. The
/// view lists the chooser first and then the nearest, and it lists each
/// running power row once.
pub fn tactic_probes() -> crate::probe::Checks {
    vec![
        (
            "tactic_view_sees_what_the_chooser_sees",
            tactic_view_filter(),
        ),
        ("tactic_view_lists_each_row_once", tactic_view_rows()),
    ]
}

/// The chooser of the tactic probes: ID 1, faction `FRIENDLY_1`, standing at
/// (1.5 m, 2 m) facing north, with a sight of `TACTIC_SIGHT_M`.
const TACTIC_ME: [f32; 2] = [1.5, 2.0];
const TACTIC_SIGHT_M: f32 = 6.0;

/// One case of `tactic_view_filter`: its name, the character's ID, where it
/// stands (metres), its faction, whether it lives, its Stealth total in
/// stealth mode, the chooser's sight (metres), and whether the view lists
/// it.
type ViewCase = (
    &'static str,
    u32,
    [f32; 2],
    u8,
    bool,
    Option<i16>,
    f32,
    bool,
);

fn tactic_view_filter() -> Result<String, String> {
    use crate::combat::sheet::factions::{FRIENDLY_1, HOSTILE_1};
    let far = 20.0;
    let cases: [ViewCase; 10] = [
        (
            "the chooser itself",
            1,
            TACTIC_ME,
            FRIENDLY_1,
            true,
            None,
            TACTIC_SIGHT_M,
            true,
        ),
        (
            "a foe in sight",
            2,
            [1.5, 3.5],
            HOSTILE_1,
            true,
            None,
            TACTIC_SIGHT_M,
            true,
        ),
        (
            "an ally in sight",
            3,
            [2.5, 3.0],
            FRIENDLY_1,
            true,
            None,
            TACTIC_SIGHT_M,
            true,
        ),
        (
            "a foe behind the wall",
            4,
            [-3.5, -2.0],
            HOSTILE_1,
            true,
            None,
            far,
            false,
        ),
        (
            "a foe through the doorway",
            5,
            [1.4, -2.0],
            HOSTILE_1,
            true,
            None,
            TACTIC_SIGHT_M,
            true,
        ),
        (
            "a foe in stealth mode",
            6,
            [0.5, 3.0],
            HOSTILE_1,
            true,
            Some(100),
            TACTIC_SIGHT_M,
            false,
        ),
        (
            "the same foe not in stealth mode",
            6,
            [0.5, 3.0],
            HOSTILE_1,
            true,
            None,
            TACTIC_SIGHT_M,
            true,
        ),
        (
            "a foe past its sight",
            7,
            [1.0, -9.0],
            HOSTILE_1,
            true,
            None,
            TACTIC_SIGHT_M,
            false,
        ),
        (
            "the same foe with a longer sight",
            7,
            [1.0, -9.0],
            HOSTILE_1,
            true,
            None,
            far,
            true,
        ),
        (
            "a dead foe in sight",
            8,
            [1.5, 3.0],
            HOSTILE_1,
            false,
            None,
            TACTIC_SIGHT_M,
            false,
        ),
    ];
    let level = doorway_level();
    let book = &rules::DEFAULTS;
    let me = tactic_me();
    let visible = |from, to| level.sees(None, from, to);
    let hostile = |entry: &super::Seen| entry.faction == HOSTILE_1;
    let ally = |entry: &super::Seen| entry.faction == FRIENDLY_1;
    let wrong: Vec<_> = cases
        .iter()
        .filter_map(
            |&(name, id, at, faction, alive, stealth, sight_m, listed)| {
                let entry = super::Seen {
                    alive,
                    stealth,
                    ..seen_gun_target(id, at, faction)
                };
                let sees = |entry: &super::Seen| {
                    super::in_sight(
                        (&me.ps, sight_m / UNIT),
                        (super::Eyes::default(), true),
                        &visible,
                        entry,
                        book,
                    )
                };
                let got = super::in_view(me.id, &entry, (&hostile, &ally), &sees).is_some();
                (got != listed).then_some((name, got))
            },
        )
        .collect();
    crate::probe::check(
        wrong.is_empty(),
        format!("{} cases; wrong (case, listed): {wrong:?}", cases.len()),
    )
}

fn tactic_me() -> super::Seen {
    use crate::combat::sheet::factions::FRIENDLY_1;
    let mut me = seen_gun_target(1, TACTIC_ME, FRIENDLY_1);
    me.ps = MotionState::standing(me.ps.origin, 90.0);
    me
}

/// A foe with three lasting effects of row 282 and one of row 9, under
/// Valor and knocked down, and an ally with nothing on it. The view lists
/// the chooser first, then the ally at 1 m and the foe at 2 m. The foe's
/// rows are 282 and 9, each once, with the time left of the latest effect
/// of each, and its statuses are Valor and knocked down.
fn tactic_view_rows() -> Result<String, String> {
    use crate::combat::effects::{Lasting, Modifies};
    use crate::combat::sheet::factions::{FRIENDLY_1, HOSTILE_1};
    use crate::hooks::status;
    let now = 10_000;
    let me = tactic_me();
    let foe = seen_gun_target(2, [TACTIC_ME[0], TACTIC_ME[1] + 2.0], HOSTILE_1);
    let ally = seen_gun_target(3, [TACTIC_ME[0] + 1.0, TACTIC_ME[1]], FRIENDLY_1);
    let mut fighter = crate::combat::Fighter::fresh(100, 100);
    let slots = [(282, 12_000), (9, 11_000), (282, 13_000), (282, 12_500)];
    for (slot, (spell, until)) in fighter.effects.lasting.iter_mut().zip(slots) {
        *slot = Some(Lasting {
            modifies: Modifies::Visual,
            amount: 0,
            of: 0,
            until,
            spell,
            by: 0,
            id: 0,
            at: 0,
            third: 0,
            subtype: Default::default(),
        });
    }
    fighter.effects.valor = (1, now + 5_000);
    fighter.saber.hand = crate::combat::saber::Hand::Knockdown;
    let on_them: Vec<super::OnIt> = super::OnIt::of(foe.id, &fighter, now).into_iter().collect();
    let seen = [foe, me, ally];
    let listed = |entry: &super::Seen| Some(entry.faction == HOSTILE_1);
    let view = super::view_of(
        (now, me.id, me.ps.origin, Some(foe.id)),
        &seen,
        &listed,
        &on_them,
    );
    let got: Vec<_> = (view.seen().iter())
        .map(|seen| {
            (
                seen.id,
                seen.foe,
                seen.spells().to_vec(),
                seen.spells_left_ms[..2].to_vec(),
                seen.statuses,
            )
        })
        .collect();
    let wanted = vec![
        (1, 0, vec![], vec![0, 0], 0),
        (3, 0, vec![], vec![0, 0], 0),
        (
            2,
            1,
            vec![282, 9],
            vec![3_000, 1_000],
            status::VALOR | status::FLOORED,
        ),
    ];
    crate::probe::check(
        got == wanted && view.target == 2,
        format!(
            "listed (id, foe, rows, ms left, statuses): {got:?}, target {}",
            view.target
        ),
    )
}

/// A wild rancor (`perspace = 1.0`, `hitdist = 7.0`) has its strike reach
/// capped by `creatures.beasts.max_hit_distance_m` (`1.5 m`) so it reaches
/// `~2.88 m` rather than `8.38 m`, while a normal beast (`hitdist = 1.0`)
/// is unchanged.
fn rancor_small_reach_is_capped() -> Result<String, String> {
    let rancor = crate::module::Strike {
        hit_distance: 7.0,
        ..crate::module::Strike::BLANK
    };
    let normal = crate::module::Strike {
        hit_distance: 1.0,
        ..crate::module::Strike::BLANK
    };
    let rancor_m = crate::world::strikes::strike_reach(&rancor, 1.0) * UNIT;
    let normal_m = crate::world::strikes::strike_reach(&normal, 0.6) * UNIT;
    let max_m =
        1.0 + rules::creatures::beasts::MAX_HIT_DISTANCE_M + crate::motion::HALF_WIDTH * UNIT;
    let ok = (rancor_m - max_m).abs() < 0.01
        && rancor_m < 3.0
        && (normal_m - (1.6 + crate::motion::HALF_WIDTH * UNIT)).abs() < 0.01;
    let detail =
        format!("rancor_small {rancor_m:.2} m (cap {max_m:.2} m), kath_hound {normal_m:.2} m");
    if ok { Ok(detail) } else { Err(detail) }
}

/// A beast's strike (`Strike`) hits when the target is inside its capped
/// reach and forward arc, misses when the target stands beyond the capped
/// reach (`5.0 m` < old `8.38 m`), and misses when the target moves behind
/// the beast before the hit moment.
fn beast_strike_requires_facing_arc() -> Result<String, String> {
    use crate::combat::Sheet;
    use crate::combat::sheet::{Delivery, Weapon, damage_types, factions};
    use crate::module::{ObjectData, ObjectKind, Placement, Repute, Strike};
    use crate::{Guests, StepReason, TickInput, WorldConfig};

    let claw = Weapon {
        base_item: 83,
        delivery: Delivery::Melee,
        dice: 2,
        die: 6,
        damage_types: damage_types::SLASHING,
        proficiency: None,
        focus: None,
        specialization: None,
        ..Weapon::UNARMED
    };
    let strike = Strike {
        weapon: Some(claw),
        hit_distance: 7.0,
        hit_ms: 400,
    };
    let floor_at = |x: f32, y: f32| crate::determinism::ground_point(x, y, 0.0);
    let run_case = |player_y: f32| -> Result<(i32, i32), String> {
        let beast = ObjectData {
            kind: ObjectKind::Creature,
            tag: "rancor".into(),
            personal_space: 1.0,
            strike: Some(strike),
            sheet: Some(Sheet {
                bab: 30,
                abilities: [18, 10, 14, 4, 10, 6],
                faction: factions::HOSTILE_1,
                max_hp: 200,
                ..Sheet::commoner()
            }),
            ..ObjectData::unknown("rancor", floor_at(-4.0, 0.0), 0.0)
        };
        let ground = crate::determinism::proving_ground();
        let mut data = (**ground.module().ok_or("no ground module")?).clone();
        data.entry.position = floor_at(-4.0, player_y);
        data.placements.push(Placement::Own(beast));
        data.repute = Repute::at_war([factions::HOSTILE_1, factions::PLAYER]);
        let level = ground.with_module(data);
        let mut world = crate::world::SimWorld::new(
            WorldConfig {
                seed: 1,
                seats: 1,
                wanderers: 0,
                spawn: floor_at(-4.0, player_y),
                yaw: 180.0,
                sheet: Sheet {
                    faction: factions::PLAYER,
                    max_hp: 200,
                    ..Sheet::commoner()
                },
                guests: Guests::Avatars,
            },
            level,
        )
        .map_err(|e| e.to_string())?;
        let snap0 = world.snapshot();
        let player_id = snap0.own(crate::Seat(0)).ok_or("no player")?.id;
        let beast_id = snap0
            .entities
            .iter()
            .find(|e| matches!(e.kind, crate::Kind::Object(ObjectKind::Creature, _)))
            .map(|e| e.id)
            .ok_or("no beast entity")?;
        // Read live origins in JA units so we keep the beast pinned and place
        // the player behind it cleanly without unit mixups.
        let (beast_origin, forward_yaw) = {
            let mut q = world.world.query::<(
                &crate::world::Id,
                &mut crate::world::Player,
                &mut crate::world::Fighting,
            )>();
            let mut beast_o = None;
            let mut player_o = None;
            for (id, p, mut f) in q.iter_mut(&mut world.world) {
                if id.0 == beast_id {
                    f.0.target = Some(player_id);
                    beast_o = Some(p.0.origin);
                } else if id.0 == player_id {
                    player_o = Some(p.0.origin);
                }
            }
            let bo = beast_o.ok_or("beast body missing")?;
            let po = player_o.ok_or("player body missing")?;
            let yaw = crate::math::atan2_deg(po[1] - bo[1], po[0] - bo[0]);
            for (id, mut p, _) in q.iter_mut(&mut world.world) {
                if id.0 == beast_id {
                    p.0.face(yaw);
                }
            }
            (bo, yaw)
        };
        let mut snap = world.snapshot();
        let start_hp = snap
            .entities
            .iter()
            .find(|e| e.id == player_id)
            .and_then(|e| e.fighter)
            .map_or(0, |f| f.hp);
        for tick in 1..=250u64 {
            {
                let mut q = world
                    .world
                    .query::<(&crate::world::Id, &mut crate::world::Player)>();
                for (id, mut p) in q.iter_mut(&mut world.world) {
                    if id.0 == beast_id {
                        p.0.origin = beast_origin;
                        p.0.face(forward_yaw);
                    }
                }
            }
            snap = crate::step(
                &mut world,
                tick,
                &TickInput::default(),
                8,
                StepReason::Authority,
            );
        }
        let end_hp = snap
            .entities
            .iter()
            .find(|e| e.id == player_id)
            .and_then(|e| e.fighter)
            .map_or(0, |f| f.hp);
        Ok((start_hp, end_hp))
    };
    let (s_in, e_in) = run_case(2.0)?;
    let (s_far, e_far) = run_case(5.0)?;
    let beast_ps = MotionState::standing([0.0, 0.0, 0.0], 0.0);
    let front_ok = crate::world::strikes::beast_in_arc_with_rules(
        &beast_ps,
        [2.0 / UNIT, 0.0],
        &rules::DEFAULTS,
    );
    let side_ok = !crate::world::strikes::beast_in_arc_with_rules(
        &beast_ps,
        [0.0, 2.0 / UNIT],
        &rules::DEFAULTS,
    );
    let behind_ok = !crate::world::strikes::beast_in_arc_with_rules(
        &beast_ps,
        [-2.0 / UNIT, 0.0],
        &rules::DEFAULTS,
    );
    let ok = e_in < s_in && e_far == s_far && front_ok && side_ok && behind_ok;
    let detail = format!(
        "at 2m: {s_in}->{e_in}, at 5m: {s_far}->{e_far}, arc=(front:{front_ok}, side_miss:{side_ok}, behind_miss:{behind_ok})"
    );
    if ok { Ok(detail) } else { Err(detail) }
}
