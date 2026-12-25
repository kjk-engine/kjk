//! The probes of `objects` (`kjk sim probes`): blows on the proving
//! ground's door and on placeables added beside it.

use crate::action::{Action, Verb};
use crate::combat::damage::Source;
use crate::combat::gear::weapon_traits::DOOR_CUTTING;
use crate::combat::sheet::{Weapon, damage_types};
use crate::input::Seat;
use crate::module::{ObjectData, ObjectKind, Opens, Placement, Toughness};
use crate::notice::Notice;
use crate::snapshot::{ObjectState, SimId, lock, look};

/// The probe's scripts: a struck object tells whoever struck it
/// (`SendMessageToPC(<getter>(), words)`), by catalog routine.
const CATALOG: &str = r#"
// 0
void SendMessageToPC(object oPlayer, string szMessage);
// 1
object GetLastDamager();
// 2
object GetLastKiller();
// 3
object GetObjectByTag(string sTag, int nNth = 0);
// 4
void DoDoorAction(object oTargetDoor, int nDoorAction);
int DOOR_ACTION_BASH = 2;
// 5
object GetLastAttacker(object oAttackee = OBJECT_SELF);
// 6
void ActionAttack(object oAttackee, int bPassive = FALSE);
// 7
object GetLastOpenedBy();
// 8
object GetLastUsedBy();
"#;
const SAYS: [(&str, u16, &str); 5] = [
    ("probe_damaged", 1, "damaged"),
    ("probe_broke", 2, "broke"),
    ("probe_attacked", 1, "attacked"),
    ("probe_opened", 7, "opened"),
    ("probe_used", 8, "used"),
];

fn library() -> crate::script::Library {
    use fmt_odyssey::ncs::{Const, Op};
    let says = SAYS.map(|(name, getter, words)| {
        let mut asm = script_ncs::probes::Asm::default();
        asm.op(Op::Const(Const::String(words.as_bytes().to_vec())))
            .op(Op::Action {
                routine: getter,
                args: 0,
            })
            .op(Op::Action {
                routine: 0,
                args: 2,
            })
            .op(Op::Retn);
        (name.to_string(), asm.build())
    });
    // `SendMessageToPC(GetLastAttacker(), "attacked")`: `OnMeleeAttacked`.
    let mut attacked = script_ncs::probes::Asm::default();
    attacked
        .op(Op::Const(Const::String(b"attacked".to_vec())))
        .op(Op::Const(Const::Object(0)))
        .op(Op::Action {
            routine: 5,
            args: 1,
        })
        .op(Op::Action {
            routine: 0,
            args: 2,
        })
        .op(Op::Retn);
    // The bruiser's heartbeat: `DoDoorAction(GetObjectByTag("box"),
    // DOOR_ACTION_BASH)`.
    let mut bash = script_ncs::probes::Asm::default();
    bash.op(Op::Const(Const::Int(2)))
        .op(Op::Const(Const::Int(0)))
        .op(Op::Const(Const::String(b"box".to_vec())))
        .op(Op::Action {
            routine: 3,
            args: 2,
        })
        .op(Op::Action {
            routine: 4,
            args: 2,
        })
        .op(Op::Retn);
    // The brute's heartbeat: `ActionAttack(GetObjectByTag("chest"))`.
    let mut attack = script_ncs::probes::Asm::default();
    attack
        .op(Op::Const(Const::Int(0)))
        .op(Op::Const(Const::Int(0)))
        .op(Op::Const(Const::String(b"chest".to_vec())))
        .op(Op::Action {
            routine: 3,
            args: 2,
        })
        .op(Op::Action {
            routine: 6,
            args: 2,
        })
        .op(Op::Retn);
    crate::probe::library(
        CATALOG,
        says.into_iter().chain([
            ("probe_bash".to_string(), bash.build()),
            ("probe_attacked".to_string(), attacked.build()),
            ("probe_attack".to_string(), attack.build()),
        ]),
    )
}

/// The proving ground's door, and the objects added after its trigger.
const GATE: u32 = 0;
const CRATE: u32 = 2;
const STATUE: u32 = 3;
const VAULT: u32 = 4;
const SEALED: u32 = 5;
const THUG: u32 = 6;
const SAFE: u32 = 7;
/// Placeables the party attacks (`placeables.2da`'s `hostile`, in the
/// hostile faction), unlocked: the tank is plot (the Star Forge's stasis
/// tanks), the conductor not.
const TANK: u32 = 8;
const CONDUCTOR: u32 = 9;
/// Of a `hostile` appearance too, but neutral: not attacked.
const CALM: u32 = 10;
/// A second plot tank, struck by a blow aimed at the gate.
const TANK_2: u32 = 11;
/// The step whose blow on a tank is a stray one: the player aims at the gate.
const STRAY: usize = 13;
const HOSTILE_1: u8 = crate::combat::sheet::factions::HOSTILE_1;
const NEUTRAL: u8 = crate::combat::sheet::factions::NEUTRAL;
/// The scripted bash's own ground: its box, after the trigger.
const BOX: u32 = 2;

/// The gate's hit points (as KOTOR's doors: 60 now of 20) and hardness,
/// and what a blow on it deals before strength: two break it.
const GATE_HP: (i32, i32) = (60, 20);
const HARDNESS: u8 = 5;
const GATE_BLOW: i8 = 4;

/// Who strikes in a step: the player, or the thug (no party member).
#[derive(Clone, Copy)]
enum By {
    Player,
    Thug,
}

/// What strikes: a weapon dealing a fixed `n` before its wielder's
/// strength (a round's attack, no crit), a script's `n` points, or the
/// blast of a grenade of `spells.2da` row `row`.
#[derive(Clone, Copy)]
enum Blow {
    Weapon(i8),
    Script(u16),
    Grenade(u16),
}

/// A step: its blows (by whom, on what, with what) and seat 0's uses.
type Step = (&'static [(By, u32, Blow)], &'static [(u32, Verb)]);

const STEPS: [Step; 14] = [
    // 0: the player's blow on the locked gate lands, less its hardness.
    (&[(By::Player, GATE, Blow::Weapon(GATE_BLOW))], &[]),
    // 1: the thug's does nothing: only the party bashes.
    (&[(By::Thug, GATE, Blow::Weapon(GATE_BLOW))], &[]),
    // 2: a weapon on what is not locked, on what is plot, and short of
    // the vault's hardness: nothing, though the vault hears it was
    // attacked (its `OnMeleeAttacked`).
    (
        &[
            (By::Player, CRATE, Blow::Weapon(10)),
            (By::Player, STATUE, Blow::Weapon(10)),
            (By::Player, VAULT, Blow::Weapon(10)),
        ],
        &[],
    ),
    // 3: a script's damage hurts the crate, not the statue.
    (
        &[
            (By::Player, CRATE, Blow::Script(4)),
            (By::Player, STATUE, Blow::Script(4)),
        ],
        &[],
    ),
    // 4: Min1HP holds the sealed box at 1.
    (&[(By::Player, SEALED, Blow::Weapon(100))], &[]),
    // 5: the gate breaks: open and unlocked. Its `OnOpen` runs, its
    // `OnDeath` does not.
    (&[(By::Player, GATE, Blow::Weapon(GATE_BLOW))], &[]),
    // 6: a broken door does not close.
    (&[], &[(GATE, Verb::Close)]),
    // 7: nor is it hurt any more.
    (&[(By::Player, GATE, Blow::Weapon(GATE_BLOW))], &[]),
    // 8: a fragmentation grenade's blast breaks the safe.
    (&[(By::Player, SAFE, Blow::Grenade(FRAG))], &[]),
    // 9: the player's weapon on the tank, plot and unlocked: unhurt, it
    // hears it was attacked.
    (&[(By::Player, TANK, Blow::Weapon(10))], &[]),
    // 10: the thug's does not reach it: only the party's blows do.
    (&[(By::Thug, TANK, Blow::Weapon(10))], &[]),
    // 11: the player's weapon hurts the conductor, not plot, unlocked.
    (&[(By::Player, CONDUCTOR, Blow::Weapon(10))], &[]),
    // 12: but neither hurts nor attacks one in a neutral faction.
    (&[(By::Player, CALM, Blow::Weapon(10))], &[]),
    // 13: a blow on the second tank while the player aims at the gate (a
    // sweep at another that crosses it) is no attack on it.
    (&[(By::Player, TANK_2, Blow::Weapon(10))], &[]),
];

/// `spells.2da`'s fragmentation grenade.
const FRAG: u16 = 87;

/// Where the player stands: by the gate on its near side, on the ground's
/// own axes (metres).
const NEAR: [f32; 2] = [-1.2, 0.0];

fn floor_at([x, y]: [f32; 2]) -> [f32; 3] {
    crate::determinism::ground_point(x, y, 0.0)
}

/// A weapon whose every attack deals `n` before its wielder's strength,
/// never a critical.
fn weapon(n: i8) -> Weapon {
    Weapon {
        dice: 0,
        die: 0,
        crit_mult: 1,
        damage_types: damage_types::BLUDGEONING,
        damage_bonus: n,
        ..Weapon::UNARMED
    }
}

fn source(blow: Blow) -> Source {
    match blow {
        Blow::Weapon(n) => Source::Weapon {
            weapon: weapon(n),
            cadence_ms: crate::combat::damage::ROUND_MS as u32,
            share: 1000,
            area: false,
            second: None,
            sure: false,
        },
        Blow::Script(n) => Source::Script {
            damage: n,
            damage_type: None,
            cast: false,
            shot: None,
            staged: true,
        },
        Blow::Grenade(row) => Source::Blast { row },
    }
}

/// The proving ground with its module changed by `edit`, the probe's
/// scripts, and one seat playing the dev soldier.
fn world(
    edit: impl FnOnce(&mut crate::module::ModuleData) -> Result<(), String>,
) -> Result<super::super::SimWorld, String> {
    world_for(crate::combat::Sheet::dev_soldier(), edit)
}

/// `world` with the seat playing `sheet`.
fn world_for(
    sheet: crate::combat::Sheet,
    edit: impl FnOnce(&mut crate::module::ModuleData) -> Result<(), String>,
) -> Result<super::super::SimWorld, String> {
    let ground = crate::determinism::proving_ground();
    let mut data = (**ground.module().ok_or("the ground has no module")?).clone();
    edit(&mut data)?;
    super::super::SimWorld::new(
        crate::WorldConfig {
            seed: 1,
            seats: 1,
            wanderers: 0,
            spawn: [0.0; 3],
            yaw: 0.0,
            sheet,
            guests: crate::Guests::Avatars,
        },
        ground.with_module(data).with_scripts(library()),
    )
    .map_err(|error| error.to_string())
}

/// A placeable tagged `tag` at `at` (locked or not) with `hp` hit points
/// and `toughness`, raising the probe's damaged and death scripts.
fn placeable(tag: &str, at: [f32; 2], locked: bool, hp: i32, toughness: Toughness) -> ObjectData {
    ObjectData {
        kind: ObjectKind::Placeable,
        tag: tag.into(),
        opens: if locked { Opens::Locked } else { Opens::Never },
        hit_points: Some((hp, hp)),
        toughness,
        scripts: hooks(),
        ..ObjectData::unknown(tag, floor_at(at), 0.0)
    }
}

fn hooks() -> Vec<(String, String)> {
    vec![
        ("OnDamaged".into(), "probe_damaged".into()),
        ("OnDeath".into(), "probe_broke".into()),
    ]
}

type Ran = (Vec<crate::Snapshot>, Vec<(usize, Notice)>);

fn scenario() -> Result<Ran, String> {
    use crate::{StepReason, TickInput};

    let mut world = world(|data| {
        let Some(Placement::Own(gate)) = data.placements.first_mut() else {
            return Err("the ground's first object is not its door".into());
        };
        gate.opens = Opens::Locked;
        gate.hit_points = Some(GATE_HP);
        gate.toughness = Toughness {
            hardness: HARDNESS,
            ..Toughness::default()
        };
        gate.scripts = [hooks(), vec![("OnOpen".into(), "probe_opened".into())]].concat();
        // The player and the first hostile faction at war, as KOTOR's
        // tables have them.
        data.repute =
            crate::module::Repute::at_war([crate::combat::sheet::factions::PLAYER, HOSTILE_1]);
        let toughness = |hardness, plot, min_one_hp| Toughness {
            hardness,
            plot,
            min_one_hp,
            ..Toughness::default()
        };
        // Of a `hostile` appearance (`placeables.2da`), unlocked, in
        // `faction`: attacked by the party while that is hostile to it.
        let hostile = |tag: &str, at, plot, faction| ObjectData {
            scripts: vec![("OnMeleeAttacked".into(), "probe_attacked".into())],
            faction,
            ..placeable(
                tag,
                at,
                false,
                15,
                Toughness {
                    plot,
                    hostile: true,
                    ..Toughness::default()
                },
            )
        };
        data.placements.extend(
            [
                placeable("crate", [-2.0, -1.5], false, 10, Toughness::default()),
                placeable("statue", [-2.0, 1.5], true, 10, toughness(0, true, false)),
                ObjectData {
                    scripts: [
                        hooks(),
                        vec![("OnMeleeAttacked".into(), "probe_attacked".into())],
                    ]
                    .concat(),
                    ..placeable("vault", [-2.5, -2.0], true, 10, toughness(50, false, false))
                },
                placeable("sealed", [-2.5, 2.0], true, 5, toughness(0, false, true)),
                ObjectData::creature(
                    "thug",
                    "thug",
                    floor_at([-3.5, 0.0]),
                    crate::combat::Sheet::commoner(),
                ),
                placeable(
                    "safe",
                    [-3.0, -3.0],
                    true,
                    10,
                    toughness(HARDNESS, false, false),
                ),
                hostile("tank", [-3.0, 3.0], true, HOSTILE_1),
                hostile("conductor", [-3.5, 3.0], false, HOSTILE_1),
                hostile("calm", [-4.0, 3.0], false, NEUTRAL),
                hostile("tank_2", [-4.5, 3.0], true, HOSTILE_1),
            ]
            .map(Placement::Own),
        );
        Ok(())
    })?;
    // Who is who: the player, and each object by its index.
    let mut ids = world.world.query::<(
        &super::super::Id,
        Option<&super::super::Avatar>,
        Option<&super::super::Object>,
    )>();
    let player = ids
        .iter(&world.world)
        .find(|(_, avatar, _)| avatar.is_some())
        .map(|(id, ..)| id.0)
        .ok_or("no player")?;
    let objects: Vec<(u32, SimId)> = ids
        .iter(&world.world)
        .filter_map(|(id, _, object)| Some((object?.index, id.0)))
        .collect();
    let id_of = |index: u32| {
        objects
            .iter()
            .find(|(at, _)| *at == index)
            .map(|(_, id)| *id)
            .ok_or(format!("no object {index}"))
    };
    let mut snapshots = Vec::new();
    let mut notices = Vec::new();
    let places: Vec<(u32, [f32; 3])> = world
        .world
        .query::<(&super::super::Object,)>()
        .iter(&world.world)
        .filter_map(|(object,)| Some((object.index, object.facts.as_deref()?.position)))
        .collect();
    for (step, (blows, uses)) in STEPS.iter().enumerate() {
        // The player aims at what it strikes (its eyes on the middle of the
        // thing's pick volume), but at the gate in the stray step.
        let aimed = match blows.first() {
            Some(_) if step == STRAY => Some(GATE),
            Some(&(By::Player, target, _)) => Some(target),
            _ => None,
        };
        let aim_at = aimed.and_then(|index| places.iter().find(|(at, _)| *at == index));
        let mut players = world
            .world
            .query::<(&super::super::Avatar, &mut super::super::Player)>();
        let mut angles = None;
        for (_, mut player) in players.iter_mut(&mut world.world) {
            let at = floor_at(NEAR);
            player.0.origin[0] = at[0] / collision::UNIT;
            player.0.origin[1] = at[1] / collision::UNIT;
            if let Some((_, [x, y, z])) = aim_at {
                let eyes = crate::math::scale(
                    crate::math::add(player.0.origin, [0.0, 0.0, player.0.eye_height]),
                    collision::UNIT,
                );
                let middle = z + crate::target::PLACEABLE_HEIGHT * 0.5 - eyes[2];
                let (dx, dy) = (x - eyes[0], y - eyes[1]);
                let yaw = crate::math::atan2_deg(dy, dx);
                let pitch = -crate::math::atan2_deg(middle, (dx * dx + dy * dy).sqrt());
                // The command's angles, less what the sim adds to them.
                let wanted = [pitch, yaw, 0.0].map(crate::math::degrees_to_short);
                angles = Some(std::array::from_fn(|axis| {
                    wanted[axis].wrapping_sub(player.0.view_offset[axis])
                }));
            }
        }
        for &(by, target, blow) in *blows {
            let hit = super::super::Hit {
                attacker: match by {
                    By::Player => player,
                    By::Thug => id_of(THUG)?,
                },
                target: id_of(target)?,
                source: source(blow),
                point: None,
                direction: None,
            };
            world.world.resource_mut::<super::super::Hits>().0.push(hit);
        }
        let mut input = TickInput::default();
        if let Some(angles) = angles {
            input.insert(
                Seat(0),
                crate::input::Command {
                    angles,
                    ..crate::input::Command::default()
                },
            );
        }
        for &(object, verb) in *uses {
            input.act(Seat(0), Action::Use { object, verb });
        }
        snapshots.push(crate::step(
            &mut world,
            step as u64 + 1,
            &input,
            8,
            StepReason::Authority,
        ));
        notices.extend(
            world
                .take_notices()
                .into_iter()
                .map(|(_, notice)| (step, notice)),
        );
    }
    Ok((snapshots, notices))
}

/// How long the scripted bash may take (sim ms), stepped 100 ms at a time.
const BASH_WITHIN_MS: u64 = 30_000;

/// A bruiser whose heartbeat asks it to bash a locked box beside it
/// (`DoDoorAction(…, DOOR_ACTION_BASH)`, as `k_ai_master` does for a door
/// in its way), stepped until the box breaks: when it broke (sim ms), and
/// the box's state then.
fn scripted() -> Result<(Option<u64>, Option<ObjectState>), String> {
    let mut world = world(|data| {
        data.placements.extend(
            [
                placeable("box", [-2.0, -1.0], true, 10, Toughness::default()),
                ObjectData {
                    scripts: vec![("ScriptHeartbeat".into(), "probe_bash".into())],
                    ..ObjectData::creature(
                        "bruiser",
                        "bruiser",
                        floor_at([-3.5, -1.0]),
                        crate::combat::Sheet::commoner(),
                    )
                },
            ]
            .map(Placement::Own),
        );
        Ok(())
    })?;
    let input = crate::TickInput::default();
    let mut last = None;
    for tick in 1..=BASH_WITHIN_MS / 100 {
        let snapshot = crate::step(&mut world, tick, &input, 100, crate::StepReason::Authority);
        last = state(std::slice::from_ref(&snapshot), 0, BOX);
        if last.is_some_and(|state| state.lock == lock::UNLOCKED) {
            return Ok((Some(snapshot.time_ms), last));
        }
    }
    let report = &world
        .world
        .resource::<super::super::scripts::Scripts>()
        .report;
    Err(format!(
        "not broken: {last:?}; runs {:?} calls {:?} gaps {:?} actions {:?} faults {:?}",
        report.runs, report.calls, report.gaps, report.actions, report.faults
    ))
}

/// How long the player holds attack at the gate by hand (sim ms), stepped
/// 50 ms at a time.
const BY_HAND_MS: u64 = 6_000;

/// The player playing `sheet`, at the near side of the gate (of
/// `hardness`) facing its middle, holding attack: the gate's state after
/// its own shots or punches, through the sim's delivery (`fire`,
/// `strikes`), not hits put in by hand.
fn by_hand(sheet: crate::combat::Sheet, hardness: u8) -> Result<ObjectState, String> {
    let mut gate_at = [0.0; 3];
    let mut world = world_for(sheet, |data| {
        let Some(Placement::Own(gate)) = data.placements.first_mut() else {
            return Err("the ground's first object is not its door".into());
        };
        gate.opens = Opens::Locked;
        gate.hit_points = Some(GATE_HP);
        gate.toughness.hardness = hardness;
        gate_at = gate.position;
        Ok(())
    })?;
    let at = floor_at(NEAR);
    let mut players = world
        .world
        .query::<(&super::super::Avatar, &mut super::super::Player)>();
    for (_, mut player) in players.iter_mut(&mut world.world) {
        player.0.origin[0] = at[0] / collision::UNIT;
        player.0.origin[1] = at[1] / collision::UNIT;
        player.0.view_offset = [0; 3];
    }
    let eye = [at[0], at[1], at[2] + 1.6];
    let (pitch, yaw) = crate::combat::mind::aim(eye, [gate_at[0], gate_at[1], gate_at[2] + 1.2]);
    let mut input = crate::TickInput::default();
    input.insert(
        Seat(0),
        crate::Command {
            angles: crate::moves::view_angles(pitch, yaw),
            buttons: crate::buttons::ATTACK,
            ..crate::Command::default()
        },
    );
    let mut last = None;
    for tick in 1..=BY_HAND_MS / 50 {
        let snapshot = crate::step(&mut world, tick, &input, 50, crate::StepReason::Authority);
        last = state(std::slice::from_ref(&snapshot), 0, GATE);
    }
    last.ok_or("no gate".into())
}

/// The dev soldier holding `weapon` in the right hand alone.
fn holding(weapon: Weapon) -> crate::combat::Sheet {
    crate::combat::Sheet {
        weapons: [Some(weapon), None],
        ..crate::combat::Sheet::dev_soldier()
    }
}

/// A stun baton (`baseitems.2da` row 1) with `traits`
/// (`gear::weapon_traits`): TSL's plasma torch is one with Door Cutting.
fn baton(traits: u8) -> Weapon {
    Weapon {
        base_item: 1,
        delivery: crate::combat::Delivery::Baton,
        traits,
        ..weapon(GATE_BLOW)
    }
}

/// A lightsaber (`Delivery::Saber`) without `DOOR_SABERING` trait bits.
fn saber() -> Weapon {
    Weapon {
        base_item: 8,
        delivery: crate::combat::Delivery::Saber(crate::combat::sheet::SaberShape::Single),
        traits: 0,
        ..weapon(GATE_BLOW)
    }
}

/// An NPC beside `GATE` (`hardness`, `plot`) ordered to bash it with `sheet`'s
/// held weapon via `Action::Bash`, stepped through `BY_HAND_MS`. Used where
/// JA saber clips are absent from the proving ground (`AnimTable::stand_in`).
fn scripted_bash(
    sheet: crate::combat::Sheet,
    hardness: u8,
    plot: bool,
) -> Result<ObjectState, String> {
    let mut world = world(|data| {
        let Some(Placement::Own(gate)) = data.placements.first_mut() else {
            return Err("the ground's first object is not its door".into());
        };
        gate.opens = Opens::Locked;
        gate.hit_points = Some((10, 10));
        gate.toughness.hardness = hardness;
        gate.toughness.plot = plot;
        data.placements.push(Placement::Own(ObjectData::creature(
            "bruiser",
            "bruiser",
            floor_at(NEAR),
            sheet,
        )));
        Ok(())
    })?;
    let mut ids = world
        .world
        .query::<(&super::super::Id, Option<&super::super::Object>)>();
    let gate = ids
        .iter(&world.world)
        .find(|(_, object)| object.is_some_and(|object| object.index == GATE))
        .map(|(id, _)| id.0)
        .ok_or("no gate")?;
    let bruiser = ids
        .iter(&world.world)
        .find(|(_, object)| object.is_some_and(|object| object.kind == ObjectKind::Creature))
        .map(|(id, _)| id.0)
        .ok_or("no bruiser")?;
    world
        .world
        .resource_mut::<super::super::scripts::Scripts>()
        .state
        .queue(
            script_ncs::vm::ObjectId(bruiser.0),
            crate::script::actions::Action::Bash {
                door: script_ncs::vm::ObjectId(gate.0),
            },
        );
    let input = crate::TickInput::default();
    let mut last = None;
    for tick in 1..=BY_HAND_MS / 100 {
        let snapshot = crate::step(&mut world, tick, &input, 100, crate::StepReason::Authority);
        last = state(std::slice::from_ref(&snapshot), 0, GATE);
    }
    last.ok_or("no gate".into())
}

/// How long a script's attack of an object may take (sim ms), and how long
/// the player stands out of its reach first, stepped 100 ms at a time.
const ATTACK_WITHIN_MS: u64 = 30_000;
const AWAY_MS: u64 = 5_000;
/// The chest a script's attack strikes, after the trigger: unlocked, so no
/// Bash breaks it, with the probe's attacked, damaged and death scripts.
const CHEST: u32 = 2;

fn chest(at: [f32; 2]) -> ObjectData {
    let mut chest = placeable("chest", at, false, 10, Toughness::default());
    chest
        .scripts
        .push(("OnMeleeAttacked".into(), "probe_attacked".into()));
    chest
}

/// Steps `world` 100 ms at a time until the chest breaks or `until_ms`
/// (sim ms): when it broke, its state then; the notices said go into
/// `notices`.
fn until_broken(
    world: &mut super::super::SimWorld,
    ticks: &mut u64,
    until_ms: u64,
    notices: &mut Vec<Notice>,
) -> (Option<u64>, Option<ObjectState>) {
    let input = crate::TickInput::default();
    let mut last = None;
    while *ticks < until_ms / 100 {
        *ticks += 1;
        let snapshot = crate::step(world, *ticks, &input, 100, crate::StepReason::Authority);
        notices.extend(world.take_notices().into_iter().map(|(_, notice)| notice));
        last = state(std::slice::from_ref(&snapshot), 0, CHEST);
        if last.is_some_and(|state| state.state == look::DEAD) {
            return (Some(snapshot.time_ms), last);
        }
    }
    (None, last)
}

/// A brute whose heartbeat has it attack an unlocked chest beside it
/// (`ActionAttack` on a placeable, KOTOR's attack of an object): it
/// strikes it, a blow a round, though no Bash would (unlocked), until it
/// breaks: when it broke. (Its scripts tell the player only: the player's
/// own attack, below, hears them.)
fn object_attacked() -> Result<Option<u64>, String> {
    let mut world = world(|data| {
        data.placements.extend(
            [
                chest([-6.5, -4.0]),
                ObjectData {
                    scripts: vec![("ScriptHeartbeat".into(), "probe_attack".into())],
                    ..ObjectData::creature(
                        "brute",
                        "brute",
                        floor_at([-5.0, -3.0]),
                        crate::combat::Sheet::commoner(),
                    )
                },
            ]
            .map(Placement::Own),
        );
        Ok(())
    })?;
    let (broke, _) = until_broken(&mut world, &mut 0, ATTACK_WITHIN_MS, &mut Vec::new());
    Ok(broke)
}

/// What `assigned` saw: the chest's damage and the attack the player was
/// left with while out of reach, when it broke once within reach, whether
/// it heard itself attacked, and the attack left after.
type Assigned = (u16, Option<SimId>, Option<u64>, bool, Option<SimId>);

/// Puts seat 0's player at `at` (the ground's own axes, metres).
fn stand(world: &mut super::super::SimWorld, at: [f32; 2]) {
    let at = floor_at(at);
    let mut players = world
        .world
        .query::<(&super::super::Avatar, &mut super::super::Player)>();
    for (_, mut player) in players.iter_mut(&mut world.world) {
        player.0.origin[0] = at[0] / collision::UNIT;
        player.0.origin[1] = at[1] / collision::UNIT;
    }
}

/// The player told to attack an unlocked chest (an `Action::Attack` queued
/// on it, as `AssignCommand(PC, ActionAttack(…))` queues it: TSL's Peragus
/// shift console), out of its reach for `AWAY_MS`, then moved within it:
/// its legs are its seat's, so nothing is struck from afar and the attack
/// waits (`SimWorld::assigned_strike`); moved to `within` it strikes.
fn assigned(within: [f32; 2]) -> Result<Assigned, String> {
    let mut world = world(|data| {
        data.placements.push(Placement::Own(chest([-6.5, 3.5])));
        Ok(())
    })?;
    let mut ids = world.world.query::<(
        &super::super::Id,
        Option<&super::super::Avatar>,
        Option<&super::super::Object>,
    )>();
    let player = ids
        .iter(&world.world)
        .find(|(_, avatar, _)| avatar.is_some())
        .map(|(id, ..)| id.0)
        .ok_or("no player")?;
    let chest = ids
        .iter(&world.world)
        .find(|(_, _, object)| object.is_some_and(|object| object.index == CHEST))
        .map(|(id, ..)| id.0)
        .ok_or("no chest")?;
    stand(&mut world, NEAR);
    world
        .world
        .resource_mut::<super::super::scripts::Scripts>()
        .state
        .queue(
            script_ncs::vm::ObjectId(player.0),
            crate::script::actions::Action::Attack {
                target: script_ncs::vm::ObjectId(chest.0),
                passive: false,
            },
        );
    let (mut ticks, mut notices) = (0, Vec::new());
    let (_, away) = until_broken(&mut world, &mut ticks, AWAY_MS, &mut notices);
    let waiting = world.assigned_strike(player);
    stand(&mut world, within);
    let (broke, _) = until_broken(&mut world, &mut ticks, ATTACK_WITHIN_MS, &mut notices);
    Ok((
        away.map_or(u16::MAX, |chest| chest.damage),
        waiting,
        broke,
        notices.contains(&Notice::Said("attacked".into())),
        world.assigned_strike(player),
    ))
}

/// `assigned`'s check: untouched out of reach, the attack waiting, then
/// broken once moved to `within`, heard attacked, nothing left queued.
fn told_strike(within: [f32; 2]) -> Result<String, String> {
    match assigned(within)? {
        (0, Some(_), Some(at), true, None) => Ok(format!(
            "untouched out of reach, the attack waiting; broke at {at} ms within it"
        )),
        seen => Err(format!(
            "(damage away, waiting, broke at, attacked, left) {seen:?}"
        )),
    }
}

/// The player picks Bash from the target menu (`Action::Bash`) on a chest
/// beside it, locked or not. A locked chest is attacked once a round until
/// it breaks. An unlocked one is refused, because Bash only breaks locks.
/// Gives the attack queued after the pick, and when the chest broke.
fn picked_bash(locked: bool) -> Result<(Option<SimId>, Option<u64>), String> {
    const AT: [f32; 2] = [-6.5, 3.5];
    let mut world = world(|data| {
        data.placements.push(Placement::Own(placeable(
            "chest",
            AT,
            locked,
            10,
            Toughness::default(),
        )));
        Ok(())
    })?;
    let mut players = world
        .world
        .query::<(&super::super::Id, &super::super::Avatar)>();
    let player = players
        .iter(&world.world)
        .map(|(id, _)| id.0)
        .next()
        .ok_or("no player")?;
    stand(&mut world, [AT[0] + 1.0, AT[1]]);
    let mut input = crate::TickInput::default();
    input.act(Seat(0), Action::Bash(CHEST));
    crate::step(&mut world, 1, &input, 100, crate::StepReason::Authority);
    let queued = world.assigned_strike(player);
    let until = if locked { ATTACK_WITHIN_MS } else { AWAY_MS };
    let (broke, _) = until_broken(&mut world, &mut 1, until, &mut Vec::new());
    Ok((queued, broke))
}

/// `picked_bash`'s check for a locked chest (broken) and an unlocked one
/// (refused, untouched).
fn picks_bash() -> Result<String, String> {
    match (picked_bash(true)?, picked_bash(false)?) {
        ((Some(_), Some(at)), (None, None)) => Ok(format!(
            "the locked chest broke at {at} ms; the unlocked one was refused"
        )),
        seen => Err(format!(
            "(locked: queued, broke at), (unlocked: queued, broke at) {seen:?}"
        )),
    }
}

/// The panel the use probe's player uses, after the chest: useable, its
/// `OnUsed` telling its user "used".
const PANEL: u32 = 3;

/// Where the use probes' player stands to strike the chest at [-6.5, 3.5]:
/// 2.7 m from it, within a conversation's range of it (4 m).
const STRIKING: [f32; 2] = [-4.0, 2.5];

/// What `used_while_attacking` saw, in order. The first value says whether
/// the panel was used in the first second. The second says whether a use
/// then waited in the player's queue. The third says whether the script's
/// attack still stood at the front of the queue. The fourth says whether
/// the panel was used in the 2 s after the queue was cleared.
type UsedWhileAttacking = (bool, bool, bool, bool);

/// The player stands at `at` and uses a panel 1 m from it. If `attacking`
/// is set, a script has first told the player to attack the chest at
/// [-6.5, 3.5]. After the first second, the probe clears the player's
/// queue, as a script's `ClearAllActions` on the player does.
fn used_while_attacking(at: [f32; 2], attacking: bool) -> Result<UsedWhileAttacking, String> {
    use crate::script::actions::Action as Queued;
    let mut world = world(|data| {
        let panel = ObjectData {
            kind: ObjectKind::Placeable,
            tag: "panel".into(),
            useable: true,
            scripts: vec![("OnUsed".into(), "probe_used".into())],
            ..ObjectData::unknown("panel", floor_at([at[0], at[1] + 1.0]), 0.0)
        };
        data.placements
            .extend([chest([-6.5, 3.5]), panel].map(Placement::Own));
        Ok(())
    })?;
    let mut ids = world.world.query::<(
        &super::super::Id,
        Option<&super::super::Avatar>,
        Option<&super::super::Object>,
    )>();
    let player = ids
        .iter(&world.world)
        .find(|(_, avatar, _)| avatar.is_some())
        .map(|(id, ..)| id.0)
        .ok_or("no player")?;
    let chest = ids
        .iter(&world.world)
        .find(|(_, _, object)| object.is_some_and(|object| object.index == CHEST))
        .map(|(id, ..)| id.0)
        .ok_or("no chest")?;
    stand(&mut world, at);
    let who = script_ncs::vm::ObjectId(player.0);
    type Scripts = super::super::scripts::Scripts;
    if attacking {
        world.world.resource_mut::<Scripts>().state.queue(
            who,
            Queued::Attack {
                target: script_ncs::vm::ObjectId(chest.0),
                passive: false,
            },
        );
    }
    let mut ticks = 0;
    let mut used = |world: &mut super::super::SimWorld, ms: u64, using: bool| {
        let mut said = false;
        for n in 0..ms / 100 {
            ticks += 1;
            let mut input = crate::TickInput::default();
            if using && n == 0 {
                input.act(
                    Seat(0),
                    Action::Use {
                        object: PANEL,
                        verb: Verb::Use,
                    },
                );
            }
            crate::step(world, ticks, &input, 100, crate::StepReason::Authority);
            said |= (world.take_notices().into_iter())
                .any(|(_, notice)| notice == Notice::Said("used".into()));
        }
        said
    };
    let at_once = used(&mut world, 1000, true);
    let waiting = (world.world.resource::<Scripts>().state.actions.get(&who.0))
        .is_some_and(|queue| (queue.iter()).any(|q| matches!(q.action, Queued::UseObject { .. })));
    let attack_left = world.assigned_strike(player).is_some();
    world
        .world
        .resource_mut::<Scripts>()
        .state
        .actions
        .remove(&who.0);
    let after = used(&mut world, 2000, false);
    Ok((at_once, waiting, attack_left, after))
}

/// A use while a script has the player attacking waits behind the attack,
/// as KOTOR queues a click behind the character's actions, and a script
/// clearing the player's actions drops it. Peragus's turbolift console is
/// destroyed by an attack on a hidden object beside it. The blow's script
/// clears the player's actions and starts the conversation that unlocks the
/// door. A use of the console during the attack opened its menu at once,
/// which refused that conversation, and the door stayed locked for good.
/// The player here stands within reach of the chest it was told to strike.
fn use_waits_behind_attack() -> Result<String, String> {
    let free = used_while_attacking(STRIKING, false)?;
    let told = used_while_attacking(STRIKING, true)?;
    let what = format!(
        "(used in the first second, a use waiting, the attack left, used after the queue was cleared): free {free:?}, attacking {told:?}"
    );
    if free.0 && !told.0 && told.1 && told.2 && !told.3 {
        Ok(what)
    } else {
        Err(what)
    }
}

/// A use does not wait behind a script's attack on a door or placeable
/// while the player stands too far away to strike it. The sim never walks
/// a player's character, so that attack waits until the player walks back,
/// which may be never. The use goes through at once, and the attack stays
/// in the queue for when the player returns. On TSL's Peragus, a player
/// picked "[Destroy the console]" at the dormitory shift console and walked
/// off before the hidden object beside it broke. Every console and the
/// workbench in the area then did nothing when used, because each use
/// waited behind that attack (issue 1267). The player here stands 6.4 m
/// from the chest it was told to strike.
fn use_goes_past_attack_out_of_reach() -> Result<String, String> {
    let told = used_while_attacking(NEAR, true)?;
    let what = format!(
        "(used in the first second, a use waiting, the attack left, used after the queue was cleared): {told:?}"
    );
    if told.0 && !told.1 && told.2 && !told.3 {
        Ok(what)
    } else {
        Err(what)
    }
}

/// An object's state after `step`.
fn state(snapshots: &[crate::Snapshot], step: usize, index: u32) -> Option<ObjectState> {
    snapshots
        .get(step)?
        .entities
        .iter()
        .find_map(|entity| match entity.kind {
            crate::Kind::Object(_, at) if at == index => entity.object,
            _ => None,
        })
}

/// The checks of bashing (see the module documentation). For the approved
/// test `bash_doors`.
pub fn probes() -> Vec<(&'static str, Result<String, String>)> {
    let check = |ok: bool, what: String| if ok { Ok(what) } else { Err(what) };
    let (snapshots, notices) = match scenario() {
        Ok(ran) => ran,
        Err(why) => return vec![("bash_scenario", Err(why))],
    };
    let again = scenario().map(|(snapshots, _)| snapshots.last().map(crate::Snapshot::hash));
    let lost = |step, index| state(&snapshots, step, index).map(|state| state.damage);
    let said = |step: usize, words: &str| {
        notices
            .iter()
            .filter(|(at, notice)| *at == step && *notice == Notice::Said(words.into()))
            .count()
    };
    // The dev soldier's strength (16: +3) adds to the weapon's; the gate's
    // hardness comes off; KOTOR's best chance to hit (95%), a round's pace
    // (×4) and bashing's own (`BASH_TIMES`) scale it.
    let first =
        ((i32::from(GATE_BLOW) + 3 - i32::from(HARDNESS)) * 95 * 4 * super::BASH_TIMES + 50) / 100;
    let gate = |step| state(&snapshots, step, GATE);
    let round_trip = snapshots
        .last()
        .is_some_and(|last| crate::Snapshot::decode(&last.encode()).as_ref() == Ok(last));
    vec![
        (
            "blow_less_hardness",
            check(
                lost(0, GATE) == Some(first as u16) && said(0, "damaged") == 1,
                format!(
                    "gate lost {:?} (expected {first}), {notices:?}",
                    lost(0, GATE)
                ),
            ),
        ),
        (
            "only_the_party_bashes",
            check(
                lost(1, GATE) == lost(0, GATE) && said(1, "damaged") == 0,
                format!("gate lost {:?} then {:?}", lost(0, GATE), lost(1, GATE)),
            ),
        ),
        (
            "unlocked_plot_hardness_hold",
            check(
                [CRATE, STATUE, VAULT].map(|index| lost(2, index)) == [Some(0); 3]
                    && said(2, "damaged") == 0,
                format!("{:?}", [CRATE, STATUE, VAULT].map(|index| lost(2, index))),
            ),
        ),
        (
            "hardness_turned_still_attacked",
            check(
                said(2, "attacked") == 1,
                format!("{} attacked, {notices:?}", said(2, "attacked")),
            ),
        ),
        (
            "script_damage",
            check(
                lost(3, CRATE) == Some(4) && lost(3, STATUE) == Some(0),
                format!("crate {:?}, statue {:?}", lost(3, CRATE), lost(3, STATUE)),
            ),
        ),
        (
            "min_one_hp",
            check(
                lost(4, SEALED) == Some(4) && said(4, "broke") == 0,
                format!("sealed lost {:?}", lost(4, SEALED)),
            ),
        ),
        (
            "breaks_open",
            check(
                gate(5).is_some_and(|gate| gate.state != 0 && gate.lock == lock::UNLOCKED)
                    && said(5, "damaged") == 1,
                format!("gate {:?}", gate(5)),
            ),
        ),
        (
            "break_runs_on_open",
            check(
                said(5, "opened") == 1 && said(5, "broke") == 0 && said(0, "opened") == 0,
                format!(
                    "{} opened, {} broke, {notices:?}",
                    said(5, "opened"),
                    said(5, "broke")
                ),
            ),
        ),
        (
            "stays_open",
            check(
                gate(6).is_some_and(|gate| gate.state != 0),
                format!("gate {:?}", gate(6)),
            ),
        ),
        (
            "broken_takes_nothing",
            check(
                lost(7, GATE) == lost(6, GATE) && said(7, "damaged") == 0,
                format!("gate lost {:?} then {:?}", lost(6, GATE), lost(7, GATE)),
            ),
        ),
        (
            "grenade_blast",
            check(
                state(&snapshots, 8, SAFE)
                    .is_some_and(|safe| safe.lock == lock::UNLOCKED && safe.state == look::DEAD)
                    && said(8, "broke") == 1,
                format!("safe {:?}", state(&snapshots, 8, SAFE)),
            ),
        ),
        (
            "plot_unlocked_attacked",
            check(
                lost(9, TANK) == Some(0) && said(9, "attacked") == 1 && said(10, "attacked") == 0,
                format!(
                    "tank lost {:?}, attacked {} by the player and {} by the thug",
                    lost(9, TANK),
                    said(9, "attacked"),
                    said(10, "attacked")
                ),
            ),
        ),
        (
            "attacked_placeable_hurt",
            check(
                lost(11, CONDUCTOR).is_some_and(|lost| lost > 0) && said(11, "attacked") == 1,
                format!("conductor lost {:?}", lost(11, CONDUCTOR)),
            ),
        ),
        (
            "stray_blow_no_attack",
            check(
                lost(13, TANK_2) == Some(0) && said(13, "attacked") == 0,
                format!("tank_2 lost {:?}, {notices:?}", lost(13, TANK_2)),
            ),
        ),
        (
            "neutral_placeable_spared",
            check(
                lost(12, CALM) == Some(0) && said(12, "attacked") == 0,
                format!("calm lost {:?}, {notices:?}", lost(12, CALM)),
            ),
        ),
        (
            "scripted_bash",
            match scripted() {
                Ok((Some(at), state)) => Ok(format!("broke at {at} ms: {state:?}")),
                Ok((None, state)) => Err(format!("not broken: {state:?}")),
                Err(why) => Err(why),
            },
        ),
        (
            "script_attacks_an_object",
            match object_attacked() {
                Ok(Some(at)) => Ok(format!("the unlocked chest broke at {at} ms")),
                Ok(None) => Err("the unlocked chest never broke".into()),
                Err(why) => Err(why),
            },
        ),
        (
            "player_strikes_what_it_was_told_to",
            told_strike([-5.5, 3.5]),
        ),
        // 3.5 m off: within a conversation's range, out of a door's reach
        // (TSL's Peragus shift console, talked to from where it was).
        (
            "player_strikes_from_where_it_talked",
            told_strike([-3.0, 3.5]),
        ),
        ("use_waits_behind_attack", use_waits_behind_attack()),
        (
            "use_goes_past_attack_out_of_reach",
            use_goes_past_attack_out_of_reach(),
        ),
        ("player_picks_bash", picks_bash()),
        (
            "shots_bash",
            match by_hand(crate::combat::Sheet::dev_soldier(), 0).map(|gate| gate.damage) {
                Ok(lost) if lost > 0 => Ok(format!("the gate lost {lost} to blaster fire")),
                Ok(_) => Err("the blaster's bolts never hurt the gate".into()),
                Err(why) => Err(why),
            },
        ),
        (
            "fists_bash",
            match by_hand(
                crate::combat::Sheet {
                    weapons: [None; 2],
                    ..crate::combat::Sheet::dev_soldier()
                },
                0,
            )
            .map(|gate| gate.damage)
            {
                Ok(lost) if lost > 0 => Ok(format!("the gate lost {lost} to fists")),
                Ok(_) => Err("the fists never hurt the gate".into()),
                Err(why) => Err(why),
            },
        ),
        (
            "baton_bashes",
            match by_hand(holding(baton(0)), 0).map(|gate| gate.damage) {
                Ok(lost) if lost > 0 => Ok(format!("the gate lost {lost} to a stun baton")),
                Ok(_) => Err("the stun baton never hurt the gate".into()),
                Err(why) => Err(why),
            },
        ),
        (
            "door_cutting_breaks",
            match (
                by_hand(holding(baton(0)), 100),
                by_hand(holding(baton(DOOR_CUTTING)), 100),
            ) {
                (Ok(plain), Ok(cut))
                    if plain.damage == 0 && cut.lock == lock::UNLOCKED && cut.state != 0 =>
                {
                    Ok(format!(
                        "a baton lost {} to hardness 100; the torch broke it: {cut:?}",
                        plain.damage
                    ))
                }
                (plain, cut) => Err(format!("plain baton {plain:?}, door cutting {cut:?}")),
            },
        ),
        (
            "saber_cuts_hard_door",
            match (
                scripted_bash(holding(baton(0)), 125, false),
                scripted_bash(holding(saber()), 125, false),
                scripted_bash(holding(saber()), 125, true),
            ) {
                (Ok(plain), Ok(cut), Ok(plot))
                    if plain.damage == 0
                        && cut.lock == lock::UNLOCKED
                        && cut.state != 0
                        && plot.damage == 0 =>
                {
                    Ok(format!(
                        "hardness 125 stopped baton ({}); saber broke non-plot ({cut:?}) and left plot untouched ({})",
                        plain.damage, plot.damage
                    ))
                }
                (plain, cut, plot) => Err(format!("baton {plain:?}, saber {cut:?}, plot {plot:?}")),
            },
        ),
        (
            "round_trip",
            check(round_trip, "the last snapshot encodes and decodes".into()),
        ),
        (
            "deterministic",
            check(
                again == Ok(snapshots.last().map(crate::Snapshot::hash)),
                format!("{again:?}"),
            ),
        ),
    ]
}
