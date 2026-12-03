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
        .chain([("leash_holds_on_its_edge", leash_holds_on_its_edge())])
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
