//! The probes of `world::traps` (`sim::traps::probes`; the approved test
//! `traps_lifecycle`): traps on the proving ground.

use crate::action::{Action, Verb};
use crate::combat::Sheet;
use crate::combat::sheet::factions::{FRIENDLY_1, HOSTILE_1, PLAYER};
use crate::input::Seat;
use crate::inventory::{Catalog, FIRST_ITEM, Item, PARTY};
use crate::math::DetFloat as _;
use crate::module::{ObjectData, ObjectKind, Placement, Repute};
use crate::notice::Notice;
use crate::probe::check;
use crate::snapshot::trap;
use crate::traps::{Trap, TrapRow};
use crate::{StepReason, TickInput};

/// The probe's routines.
const CATALOG: &str = r#"
// 0
void SendMessageToPC(object oPlayer, string szMessage);
// 1
object GetFirstPC();
// 2
string IntToString(int nInteger);
// 3
int GetReflexAdjustedDamage(int nDamage, object oTarget, int nDC, int nSaveType, object oSaveVersus);
// 4
effect EffectPoison(int nPoisonType);
// 5
void ApplyEffectToObject(int nDurationType, effect eEffect, object oTarget, float fDuration);
// 6
object GetObjectByTag(string sTag, int nNth);
// 7
int GetIsTrapped(object oObject);
// 8
int GetTrapBaseType(object oTrapObject);
// 9
int GetTrapDetectDC(object oTrapObject);
// 10
int GetTrapDisarmDC(object oTrapObject);
// 11
int GetTrapOneShot(object oTrapObject);
// 12
int GetTrapDetectedBy(object oTrapObject, object oCreature);
// 13
int SetTrapDetectedBy(object oTrap, object oDetector);
// 14
void SetTrapDisabled(object oTrap);
// 15
object GetNearestTrapToObject(object oTarget, int nTrapDetected);
// 16
string GetTag(object oObject);
// 17
void SetCurrentStealthXP(int nCurrent);
// 18
int GetCurrentStealthXP();
// 19
void AwardStealthXP(object oTarget);
// 20
int GetStealthXPEnabled();
// 21
int GetIsEnemy(object oTarget, object oSource);
// 22
int GetIsFriend(object oTarget, object oSource);
// 23
int GetIsNeutral(object oTarget, object oSource);
// 24
void DetonateMine(object oMine);
// 25
effect EffectDamage(int nDamageAmount, int nDamageType, int nDamagePower);
// 26
object GetEnteringObject();
"#;

/// Scripts that tell the player one word.
const SAYS: [(&str, &str); 5] = [
    ("probe_sprung", "sprung"),
    ("probe_disarmed", "disarmed"),
    ("probe_gate_sprung", "gate sprung"),
    ("probe_unlocked", "unlocked"),
    ("probe_lost", "lost"),
];

fn library() -> crate::script::Library {
    use fmt_odyssey::ncs::{Const, Op};
    use script_ncs::probes::Asm;
    let pc = Op::Action {
        routine: 1,
        args: 0,
    };
    let tell = Op::Action {
        routine: 0,
        args: 2,
    };
    let mut scripts: Vec<(String, fmt_odyssey::ncs::Ncs)> = SAYS
        .map(|(name, words)| {
            let mut asm = Asm::default();
            asm.op(Op::Const(Const::String(words.as_bytes().to_vec())))
                .op(pc.clone())
                .op(tell.clone())
                .op(Op::Retn);
            (name.to_string(), asm.build())
        })
        .to_vec();
    // Tells the player 30 Reflex-adjusted against DC 100 (no save), then
    // against DC -100 (always saved).
    let mut reflex = Asm::default();
    for dc in [100, -100] {
        reflex
            .op(pc.clone())
            .op(Op::Const(Const::Int(0)))
            .op(Op::Const(Const::Int(dc)))
            .op(pc.clone())
            .op(Op::Const(Const::Int(30)))
            .op(Op::Action {
                routine: 3,
                args: 5,
            })
            .op(Op::Action {
                routine: 2,
                args: 1,
            })
            .op(pc.clone())
            .op(tell.clone());
    }
    reflex.op(Op::Retn);
    scripts.push(("probe_reflex".into(), reflex.build()));
    // Poisons the player with `poison.2da` rows 3 (no save) and 4 (always
    // saved), for good.
    let mut poison = Asm::default();
    for row in [3, 4] {
        poison
            .op(Op::Const(Const::Float(0.0)))
            .op(pc.clone())
            .op(Op::Const(Const::Int(row)))
            .op(Op::Action {
                routine: 4,
                args: 1,
            })
            .op(Op::Const(Const::Int(2)))
            .op(Op::Action {
                routine: 5,
                args: 4,
            });
    }
    poison.op(Op::Retn);
    scripts.push(("probe_poison".into(), poison.build()));
    scripts.push(("probe_routines".into(), routines_script()));
    // Run as a trap: how the trap (OBJECT_SELF) regards the player, told
    // as GetIsEnemy, GetIsFriend, GetIsNeutral.
    let mut regard = Asm::default();
    for routine in [21, 22, 23] {
        regard
            .op(Op::Const(Const::Object(0)))
            .op(pc.clone())
            .op(Op::Action { routine, args: 2 })
            .op(Op::Action {
                routine: 2,
                args: 1,
            })
            .op(pc.clone())
            .op(tell.clone());
    }
    regard.op(Op::Retn);
    scripts.push(("probe_regard".into(), regard.build()));
    // Detonates the object tagged "mine".
    let mut detonate = Asm::default();
    detonate
        .op(Op::Const(Const::Int(0)))
        .op(Op::Const(Const::String(b"mine".to_vec())))
        .op(Op::Action {
            routine: 6,
            args: 2,
        })
        .op(Op::Action {
            routine: 24,
            args: 1,
        })
        .op(Op::Retn);
    scripts.push(("probe_detonate".into(), detonate.build()));
    // Deals the creature that sprang the mine 1 point of universal damage
    // (`DAMAGE_TYPE_UNIVERSAL`, 8), at once.
    let mut blast = Asm::default();
    blast
        .op(Op::Const(Const::Float(0.0)))
        .op(Op::Action {
            routine: 26,
            args: 0,
        })
        .op(Op::Const(Const::Int(0)))
        .op(Op::Const(Const::Int(8)))
        .op(Op::Const(Const::Int(1)))
        .op(Op::Action {
            routine: 25,
            args: 3,
        })
        .op(Op::Const(Const::Int(0)))
        .op(Op::Action {
            routine: 5,
            args: 4,
        })
        .op(Op::Retn);
    scripts.push(("probe_blast".into(), blast.build()));
    // Run as a mine with no creature entering: deals the creature tagged
    // "ally" 1 point of universal damage at once, then tells the player
    // "shot".
    let mut shot = Asm::default();
    shot.op(Op::Const(Const::Float(0.0)))
        .op(Op::Const(Const::Int(0)))
        .op(Op::Const(Const::String(b"ally".to_vec())))
        .op(Op::Action {
            routine: 6,
            args: 2,
        })
        .op(Op::Const(Const::Int(0)))
        .op(Op::Const(Const::Int(8)))
        .op(Op::Const(Const::Int(1)))
        .op(Op::Action {
            routine: 25,
            args: 3,
        })
        .op(Op::Const(Const::Int(0)))
        .op(Op::Action {
            routine: 5,
            args: 4,
        })
        .op(Op::Const(Const::String(b"shot".to_vec())))
        .op(pc.clone())
        .op(tell.clone())
        .op(Op::Retn);
    scripts.push(("probe_shot".into(), shot.build()));
    let talents = crate::script::Talents {
        poisons: courses(),
        ..Default::default()
    };
    crate::probe::library_with(CATALOG, scripts, talents).with_items(Catalog::new([
        crate::world::containers::plain("probe_key"),
        crate::inventory::ItemFacts {
            trap: Some(3),
            stacking: 99,
            ..crate::world::containers::plain("g_i_trapkit004")
        },
        crate::inventory::ItemFacts {
            trap: Some(DEADLY_ROW),
            stacking: 99,
            ..crate::world::containers::plain(DEADLY_KIT)
        },
    ]))
}

/// A point of the proving ground's floor (metres, its own axes).
fn floor_at([x, y]: [f32; 2]) -> [f32; 3] {
    crate::determinism::ground_point(x, y, 0.0)
}

/// Where the probe's things stand.
const MINE_AT: [f32; 2] = [-2.0, -2.0];
const KEYED_AT: [f32; 2] = [-2.0, 2.0];
const ALLY_AT: [f32; 2] = [-6.0, -2.0];
const AWAY: [f32; 2] = [-4.0, 0.0];
const BY_GATE: [f32; 2] = [-1.2, 0.0];
/// Within reach of the mine (1.5 m off), out of its square; 5 m off.
const BY_MINE: [f32; 2] = [-3.5, -2.0];
const NEAR_MINE: [f32; 2] = [-7.0, -2.0];
const DEEP_AT: [f32; 2] = [-6.0, 2.0];
const BY_DEEP: [f32; 2] = [-6.0, 0.5];

/// The proving ground's door (its first object), and what the probe adds
/// after its trigger.
const GATE: u32 = 0;
const MINE: u32 = 2;
const KEYED: u32 = 3;
const ALLY: u32 = 4;
const DEEP: u32 = 5;

/// `traps.2da` row 3 with the probe's `script`, set against `set_dc`.
fn rows(script: &str, set_dc: u8) -> Vec<TrapRow> {
    let mut rows = vec![TrapRow::default(); 4];
    rows[3] = TrapRow {
        label: "TRAP_FRAGMENTATION_MINE_MINOR".into(),
        script: script.into(),
        set_dc,
        detect_mod: 20,
        disarm_mod: 20,
        name: 1281,
        kit: "g_i_trapkit004".into(),
        model: "v_mnfrag".into(),
        sound: "cb_gr_fragment".into(),
    };
    rows
}

/// A trap of row 3, one-shot, DCs 20.
fn frag(key: &str) -> Trap {
    Trap {
        row: 3,
        detectable: true,
        disarmable: true,
        one_shot: true,
        detect_dc: 20,
        disarm_dc: 20,
        key: key.into(),
        ..Trap::default()
    }
}

/// A trap trigger at `at`: a metre square, the hostile faction's.
fn mine(tag: &str, at: [f32; 2], key: &str, hooks: &[(&str, &str)]) -> ObjectData {
    ObjectData {
        kind: ObjectKind::Trigger,
        tag: tag.into(),
        geometry: vec![
            [-0.5, -0.5, 0.0],
            [0.5, -0.5, 0.0],
            [0.5, 0.5, 0.0],
            [-0.5, 0.5, 0.0],
        ],
        faction: HOSTILE_1,
        trap: Some(frag(key)),
        scripts: hooks
            .iter()
            .map(|(hook, script)| (hook.to_string(), script.to_string()))
            .collect(),
        ..ObjectData::unknown(tag, floor_at(at), 0.0)
    }
}

/// `poison.2da` rows 3 (never saved against: DC 100) and 4 (always saved:
/// DC 1), as their courses.
fn courses() -> Vec<crate::combat::items::Course> {
    let mut rows = vec![crate::combat::items::Course::default(); 5];
    rows[3] = crate::combat::items::Course {
        points: 3,
        every_ms: 3000,
        for_ms: 30_000,
        dc: 100,
        ..Default::default()
    };
    rows[4] = crate::combat::items::Course {
        points: 4,
        dc: 1,
        ..rows[3]
    };
    rows
}

/// `world_for` with the soldier in one seat.
fn world(script: &str) -> Result<crate::world::SimWorld, String> {
    world_for(script, Sheet::dev_soldier(), 1)
}

/// The script the door runs when it springs in `routines`: it asks the
/// trap routines about the mine and the stealth XP routines, telling the
/// player each answer.
fn routines_script() -> fmt_odyssey::ncs::Ncs {
    use fmt_odyssey::ncs::{Const, Op};
    let call = |routine: u16, args: u8| Op::Action { routine, args };
    let pc = call(1, 0);
    let mine = [
        Op::Const(Const::Int(0)),
        Op::Const(Const::String(b"mine".to_vec())),
        call(6, 2),
    ];
    let mut asm = script_ncs::probes::Asm::default();
    // Tells the int on top of the stack.
    let tell = |asm: &mut script_ncs::probes::Asm| {
        asm.op(call(2, 1)).op(pc.clone()).op(call(0, 2));
    };
    // GetIsTrapped, GetTrapBaseType, ...DetectDC, ...DisarmDC, ...OneShot.
    for routine in [7, 8, 9, 10, 11] {
        for op in mine.clone() {
            asm.op(op);
        }
        asm.op(call(routine, 1));
        tell(&mut asm);
    }
    // Detected by the PC before and after SetTrapDetectedBy (its result
    // told between).
    for routine in [12, 13, 12] {
        asm.op(pc.clone());
        for op in mine.clone() {
            asm.op(op);
        }
        asm.op(call(routine, 2));
        tell(&mut asm);
    }
    // The nearest trap the PC detected: the mine.
    asm.op(Op::Const(Const::Int(1)))
        .op(pc.clone())
        .op(call(15, 2))
        .op(call(16, 1))
        .op(pc.clone())
        .op(call(0, 2));
    // Disabled, it is trapped no more.
    for op in mine.clone() {
        asm.op(op);
    }
    asm.op(call(14, 1));
    for op in mine.clone() {
        asm.op(op);
    }
    asm.op(call(7, 1));
    tell(&mut asm);
    // Stealth XP: 500 clamped to the area's 100; awarded; then none, off.
    asm.op(Op::Const(Const::Int(500))).op(call(17, 1));
    asm.op(call(18, 0));
    tell(&mut asm);
    asm.op(pc.clone()).op(call(19, 1));
    asm.op(call(18, 0));
    tell(&mut asm);
    asm.op(call(20, 0));
    tell(&mut asm);
    asm.op(Op::Retn);
    asm.build()
}

/// The proving ground with a mine (its row running `script`), a keyed
/// trap, a creature of the traps' faction, a trap no one disarms (DC 40)
/// and the door trapped; the player's faction at war with theirs; `seats`
/// players with `sheet`.
fn world_for(script: &str, sheet: Sheet, seats: u8) -> Result<crate::world::SimWorld, String> {
    world_set(script, sheet, seats, 15)
}

/// `world_for`, the mine's row set against `set_dc`.
fn world_set(
    script: &str,
    sheet: Sheet,
    seats: u8,
    set_dc: u8,
) -> Result<crate::world::SimWorld, String> {
    world_shaped(script, sheet, seats, set_dc, |_| {})
}

/// `world_set`, its module then changed by `shape`.
fn world_shaped(
    script: &str,
    sheet: Sheet,
    seats: u8,
    set_dc: u8,
    shape: impl FnOnce(&mut crate::module::ModuleData),
) -> Result<crate::world::SimWorld, String> {
    world_on(trap_level(script, set_dc, shape)?, sheet, seats)
}

/// The level of `world_shaped`.
fn trap_level(
    script: &str,
    set_dc: u8,
    shape: impl FnOnce(&mut crate::module::ModuleData),
) -> Result<super::super::Level, String> {
    let ground = crate::determinism::proving_ground();
    let mut data = (**ground.module().ok_or("the ground has no module")?).clone();
    let Some(Placement::Own(gate)) = data.placements.first_mut() else {
        return Err("the ground's first object is not its door".into());
    };
    gate.faction = HOSTILE_1;
    gate.trap = Some(frag(""));
    let gate_script = if script == "probe_routines" {
        "probe_routines"
    } else {
        "probe_gate_sprung"
    };
    gate.scripts = vec![("OnTrapTriggered".into(), gate_script.into())];
    data.placements.extend(
        [
            mine("mine", MINE_AT, "", &[("OnDisarm", "probe_disarmed")]),
            mine(
                "keyed",
                KEYED_AT,
                "probe_key",
                &[("OnDisarm", "probe_disarmed")],
            ),
            ObjectData {
                sheet: Some(Sheet {
                    faction: HOSTILE_1,
                    ..Sheet::commoner()
                }),
                ..ObjectData::unknown("ally", floor_at(ALLY_AT), 0.0)
            },
            ObjectData {
                trap: Some(Trap {
                    disarm_dc: 40,
                    ..frag("")
                }),
                ..mine("deep", DEEP_AT, "", &[])
            },
        ]
        .map(Placement::Own),
    );
    data.traps = rows(script, set_dc);
    data.area_stealth = crate::module::AreaStealth {
        mod_listen: 0,
        xp_max: 100,
        xp_current: 60,
        xp_loss: 20,
        xp_enabled: true,
    };
    let war = [usize::from(PLAYER), usize::from(HOSTILE_1)];
    data.repute = Repute {
        rows: (0..7)
            .map(|a| {
                (0..7)
                    .map(|b| match (a, b) {
                        _ if a == b => 100,
                        _ if war.contains(&a) && war.contains(&b) => 0,
                        _ => 50,
                    })
                    .collect()
            })
            .collect(),
    };
    shape(&mut data);
    Ok(ground.with_module(data).with_scripts(library()))
}

/// A world on `level` with `seats` players playing `sheet`.
fn world_on(
    level: super::super::Level,
    sheet: Sheet,
    seats: u8,
) -> Result<crate::world::SimWorld, String> {
    crate::world::SimWorld::new(
        crate::WorldConfig {
            seed: 1,
            seats,
            wanderers: 0,
            spawn: [0.0; 3],
            yaw: 0.0,
            sheet,
            guests: crate::Guests::Avatars,
        },
        level,
    )
    .map_err(|error| error.to_string())
}

/// Puts the player at `player` and the ally at `ally` (metres).
fn place(world: &mut crate::world::SimWorld, player: [f32; 2], ally: [f32; 2]) {
    place_with(world, player, ALLY, ally);
}

/// Puts the player at `player` and object `index` at `other` (metres).
fn place_with(world: &mut crate::world::SimWorld, player: [f32; 2], index: u32, other: [f32; 2]) {
    use crate::world::{Avatar, Object, Player};
    let mut bodies = world
        .world
        .query::<(Option<&Avatar>, Option<&Object>, &mut Player)>();
    for (avatar, object, mut body) in bodies.iter_mut(&mut world.world) {
        let at = match (avatar, object) {
            (Some(_), None) => player,
            (None, Some(object)) if object.index == index => other,
            _ => continue,
        };
        let at = floor_at(at);
        body.0.origin[0] = at[0] / collision::UNIT;
        body.0.origin[1] = at[1] / collision::UNIT;
    }
}

/// Puts each seat's player where `at` says (metres), by seat.
fn place_seats(world: &mut crate::world::SimWorld, at: [[f32; 2]; 2]) {
    use crate::world::{Avatar, Player};
    let mut bodies = world.world.query::<(&Avatar, &mut Player)>();
    for (avatar, mut body) in bodies.iter_mut(&mut world.world) {
        let to = floor_at(at[usize::from(avatar.0.0.min(1))]);
        body.0.origin[0] = to[0] / collision::UNIT;
        body.0.origin[1] = to[1] / collision::UNIT;
    }
}

/// Sets object `index`'s trap bits. When the party sees the trap, the
/// players are recorded as having detected it, as every way of finding a
/// trap in play records them (`world::traps::party_sight` keeps the bit
/// only so).
fn mark(world: &mut crate::world::SimWorld, index: u32, bits: u8) {
    let mut objects = world.world.query::<&mut crate::world::Object>();
    for mut object in objects.iter_mut(&mut world.world) {
        if object.index == index {
            object.state.trap = bits;
        }
    }
    if bits & trap::PARTY_SEES == 0 {
        return;
    }
    let snapshot = world.snapshot();
    let trap_id = snapshot
        .entities
        .iter()
        .find(|entity| matches!(entity.kind, crate::Kind::Object(_, i) if i == index))
        .map(|entity| entity.id.0);
    let players: Vec<u32> = snapshot
        .entities
        .iter()
        .filter(|entity| matches!(entity.kind, crate::Kind::Avatar(_)))
        .map(|entity| entity.id.0)
        .collect();
    if let Some(trap_id) = trap_id {
        let mut state = world.script_state().clone();
        let kept = state.traps.entry(trap_id).or_default();
        for player in players {
            if !kept.detected_by.contains(&player) {
                kept.detected_by.push(player);
            }
        }
        world.set_script_state(state);
    }
}

/// Gives the party the key.
fn give_key(world: &mut crate::world::SimWorld) {
    let mut state = world.script_state().clone();
    let id = FIRST_ITEM + state.next_item;
    state.next_item += 1;
    state.items.insert(
        id,
        Item {
            template: "probe_key".into(),
            upgrades: 0,
            fitted: Vec::new(),
            holder: PARTY,
            slot: None,
            stack: 1,
            charges: 0,
            droppable: true,
            plot: false,
            identified: true,
            infinite: false,
            non_equippable: false,
        },
    );
    world.set_script_state(state);
}

/// What a run said and its snapshots' ends.
struct Ran {
    /// What was said, by phase.
    said: Vec<Vec<String>>,
    /// Whether each object stood at each phase's end, by index.
    standing: Vec<Vec<u32>>,
    last: crate::Snapshot,
}

/// The phases: the ally onto the mine; the player onto it; the player,
/// carrying the key, onto the keyed trap; the player opening the door.
/// `seen`: the party saw the mine before.
fn run(seen: bool) -> Result<Ran, String> {
    let mut world = world("probe_sprung")?;
    if seen {
        mark(&mut world, MINE, trap::PARTY_SEES);
    }
    let mut ran = Ran {
        said: Vec::new(),
        standing: Vec::new(),
        last: world.snapshot(),
    };
    let phases: [(&str, [f32; 2], [f32; 2]); 4] = [
        ("ally", AWAY, MINE_AT),
        ("player", MINE_AT, ALLY_AT),
        ("key", KEYED_AT, ALLY_AT),
        ("gate", BY_GATE, ALLY_AT),
    ];
    let mut tick = 0;
    for (name, player, ally) in phases {
        if name == "key" {
            give_key(&mut world);
        }
        let mut said = Vec::new();
        for step in 0..10 {
            tick += 1;
            place(&mut world, player, ally);
            let mut input = TickInput::default();
            if name == "gate" && step == 0 {
                input.act(
                    Seat(0),
                    Action::Use {
                        object: GATE,
                        verb: Verb::Open,
                    },
                );
            }
            ran.last = crate::step(&mut world, tick, &input, 8, StepReason::Authority);
            said.extend(
                world
                    .take_notices()
                    .into_iter()
                    .filter_map(|(_, notice)| match notice {
                        Notice::Said(words) => Some(words),
                        _ => None,
                    }),
            );
        }
        ran.said.push(said);
        ran.standing.push(
            ran.last
                .entities
                .iter()
                .filter_map(|entity| match entity.kind {
                    crate::Kind::Object(_, index) => Some(index),
                    _ => None,
                })
                .collect(),
        );
    }
    Ok(ran)
}

/// The player onto a mine whose row runs `script`: what was said, and the
/// player's fighter after.
fn spring_with(script: &str) -> Result<(Vec<String>, crate::combat::Fighter), String> {
    let mut world = world(script)?;
    let mut said = Vec::new();
    let mut last = world.snapshot();
    for tick in 1..=10 {
        place(&mut world, MINE_AT, ALLY_AT);
        last = crate::step(
            &mut world,
            tick,
            &TickInput::default(),
            8,
            StepReason::Authority,
        );
        said.extend(
            world
                .take_notices()
                .into_iter()
                .filter_map(|(_, notice)| match notice {
                    Notice::Said(words) => Some(words),
                    _ => None,
                }),
        );
    }
    let fighter = last
        .entities
        .iter()
        .find(|entity| matches!(entity.kind, crate::Kind::Avatar(_)))
        .and_then(|entity| entity.fighter)
        .ok_or("no player")?;
    Ok((said, fighter))
}

/// A mine of the player's faction, its row's script dealing 1 point to the
/// creature that springs it, sprung by the hostile creature with the
/// enemies' damage multiplier at 200%. `laid`: the player laid the mine.
/// What the creature lost (hundredths of an HP), and who its newest event
/// names as the attacker, against the player's id.
fn mine_blast(laid: bool) -> Result<(i32, bool), String> {
    use crate::combat::damage::Taken;
    let mut world = world("probe_blast")?;
    world.set_damage_taken(Taken::new(100, 200));
    let first = world.snapshot();
    let id_of = |found: &dyn Fn(&crate::Kind) -> bool| {
        first
            .entities
            .iter()
            .find(|entity| found(&entity.kind))
            .map(|entity| entity.id)
    };
    let player = id_of(&|kind| matches!(kind, crate::Kind::Avatar(_))).ok_or("no player")?;
    let mine = id_of(&|kind| matches!(kind, crate::Kind::Object(_, MINE))).ok_or("no mine")?;
    let ally = id_of(&|kind| matches!(kind, crate::Kind::Object(_, ALLY))).ok_or("no creature")?;
    let hp = |snapshot: &crate::Snapshot| {
        snapshot
            .get(ally)
            .and_then(|entity| entity.fighter)
            .map(|fighter| {
                (
                    fighter.hp,
                    fighter.newest().next().and_then(|event| event.by),
                )
            })
    };
    let (before, _) = hp(&first).ok_or("the creature has no fighter")?;
    let mut state = world.script_state().clone();
    state.traps.insert(
        mine.0,
        crate::script::TrapState {
            creator: laid.then_some(player.0),
            faction: Some(PLAYER),
            ..Default::default()
        },
    );
    world.set_script_state(state);
    let mut last = first.clone();
    for tick in 1..=10 {
        place(&mut world, AWAY, MINE_AT);
        last = crate::step(
            &mut world,
            tick,
            &TickInput::default(),
            8,
            StepReason::Authority,
        );
    }
    let (after, by) = hp(&last).ok_or("the creature is gone")?;
    Ok((before - after, by == Some(player)))
}

/// A mine the player laid deals its damage as the player's attack: the
/// enemies' damage multiplier doubles it, and the creature it struck names
/// the player as its attacker (the player then sees the damage number). A
/// mine the area placed keeps its damage as written and names no player.
fn laid_mine_damage() -> Result<String, String> {
    let laid = mine_blast(true)?;
    let placed = mine_blast(false)?;
    check(
        laid == (200, true) && placed == (100, false),
        format!(
            "laid by the player: lost {}, by the player {}; placed: lost {}, by the player {}",
            laid.0, laid.1, placed.0, placed.1
        ),
    )
}

/// What `k_trp_generic` asks of the engine beyond springing:
/// `GetReflexAdjustedDamage` (a Reflex save against the DC halves it) and
/// `EffectPoison` (a Fortitude save against the row's `dc_save` keeps it
/// off; else its points every period).
pub(crate) fn trap_routines() -> Vec<(&'static str, Result<String, String>)> {
    let reflex = spring_with("probe_reflex").map(|(said, _)| said);
    let poisoned = spring_with("probe_poison").map(|(_, fighter)| fighter.pack.poison);
    vec![
        (
            "reflex_adjusted_damage",
            check(
                reflex.as_ref().is_ok_and(|said| said == &["30", "15"]),
                format!("{reflex:?}"),
            ),
        ),
        (
            "effect_poison",
            check(
                poisoned.as_ref().is_ok_and(|poison| {
                    poison.is_some_and(|poison| {
                        poison.course.points == 3 && poison.course.every_ms == 3000
                    })
                }),
                format!("{poisoned:?}"),
            ),
        ),
        ("laid_mine_damage", laid_mine_damage()),
    ]
}

/// The checks of springing (see the module documentation).
pub(crate) fn springing() -> Vec<(&'static str, Result<String, String>)> {
    let ran = match run(false) {
        Ok(ran) => ran,
        Err(why) => return vec![("trap_scenario", Err(why))],
    };
    let seen = run(true);
    let again = run(false).map(|again| again.last.hash());
    let said = |phase: usize, words: &str| ran.said[phase].iter().any(|said| said == words);
    let stands = |phase: usize, index: u32| ran.standing[phase].contains(&index);
    vec![
        (
            "spare_own_faction",
            check(
                !said(0, "sprung") && stands(0, MINE),
                format!("{:?}", ran.said[0]),
            ),
        ),
        (
            "springs_on_hostile",
            check(said(1, "sprung"), format!("{:?}", ran.said[1])),
        ),
        (
            "one_shot_gone",
            check(!stands(1, MINE), format!("{:?}", ran.standing[1])),
        ),
        (
            "key_disarms",
            check(
                said(2, "disarmed") && !said(2, "sprung") && !stands(2, KEYED),
                format!("{:?}", ran.said[2]),
            ),
        ),
        (
            "trapped_door_springs",
            check(said(3, "gate sprung"), format!("{:?}", ran.said[3])),
        ),
        (
            "detected_still_springs",
            check(
                seen.as_ref()
                    .is_ok_and(|seen| seen.said[1].iter().any(|words| words == "sprung")),
                format!("{:?}", seen.map(|seen| seen.said[1].clone())),
            ),
        ),
        (
            "trap_runs_alike",
            check(
                again.as_ref().ok() == Some(&ran.last.hash()),
                "two runs".into(),
            ),
        ),
    ]
}

/// The soldier with `awareness` and `demolitions` ranks.
fn skilled(awareness: u8, demolitions: u8) -> Sheet {
    use crate::combat::sheet::skills;
    let mut sheet = Sheet::dev_soldier();
    sheet.skills[skills::AWARENESS] = awareness;
    sheet.skills[skills::DEMOLITIONS] = demolitions;
    sheet
}

/// What a stretch of steps saw: every notice, and the last snapshot.
struct Stretch {
    notices: Vec<(Seat, Notice)>,
    last: crate::Snapshot,
}

/// `steps` steps with the player at `at` (the ally away), `acts` asked on
/// the first; from tick `from`.
fn stretch(
    world: &mut crate::world::SimWorld,
    from: u64,
    steps: u64,
    at: [f32; 2],
    acts: &[(Seat, Action)],
) -> Stretch {
    let mut notices = Vec::new();
    let mut last = None;
    for tick in from..from + steps {
        place(world, at, ALLY_AT);
        let mut input = TickInput::default();
        if tick == from {
            for (seat, action) in acts {
                input.act(*seat, action.clone());
            }
        }
        last = Some(crate::step(world, tick, &input, 8, StepReason::Authority));
        notices.extend(world.take_notices());
    }
    Stretch {
        notices,
        last: last.unwrap_or_else(|| world.snapshot()),
    }
}

/// Object `index`'s trap bits in `snapshot`; `None` once it is gone.
fn trap_bits(snapshot: &crate::Snapshot, index: u32) -> Option<u8> {
    snapshot
        .entities
        .iter()
        .find(|entity| matches!(entity.kind, crate::Kind::Object(_, i) if i == index))
        .and_then(|entity| entity.object)
        .map(|object| object.trap)
}

/// The id of the probe's mine (`MINE`) in `snapshot`.
fn mine_id(snapshot: &crate::Snapshot) -> Result<u32, String> {
    snapshot
        .entities
        .iter()
        .find(|entity| matches!(entity.kind, crate::Kind::Object(_, MINE)))
        .map(|entity| entity.id.0)
        .ok_or_else(|| "no mine".into())
}

/// Gives trap `id` the kept faction `faction`, as laying a mine or a
/// script making one does.
fn keep_faction(world: &mut crate::world::SimWorld, id: u32, faction: u8) {
    let mut state = world.script_state().clone();
    state.traps.entry(id).or_default().faction = Some(faction);
    world.set_script_state(state);
}

/// The probe's world with its mine (`MINE`) of the faction `FRIENDLY_1`,
/// which stands at 100 with the player's faction both ways.
fn friendly_mine_world(sheet: Sheet) -> Result<crate::world::SimWorld, String> {
    world_shaped("probe_sprung", sheet, 1, 15, |data| {
        if let Some(Placement::Own(mine)) = data.placements.get_mut(MINE as usize) {
            mine.faction = FRIENDLY_1;
        }
        let (player, friend) = (usize::from(PLAYER), usize::from(FRIENDLY_1));
        data.repute.rows[player][friend] = 100;
        data.repute.rows[friend][player] = 100;
    })
}

/// A skill check's line for `skill` came, and how it went.
fn checked(notices: &[(Seat, Notice)], skill: u32) -> Option<(Option<u8>, bool)> {
    notices.iter().find_map(|(_, notice)| match notice {
        Notice::Check {
            skill: line,
            roll,
            success,
            ..
        } if *line == skill => Some((*roll, *success)),
        _ => None,
    })
}

fn said(notices: &[(Seat, Notice)], words: &str) -> bool {
    notices
        .iter()
        .any(|(_, notice)| matches!(notice, Notice::Said(said) if said == words))
}

fn refused(notices: &[(Seat, Notice)], seat: u8) -> bool {
    notices.iter().any(|(to, notice)| {
        to.0 == seat && *notice == Notice::Line(crate::world::locks::lines::CANNOT_USE_SKILL)
    })
}

/// Detecting, disarming and recovering (S5, S7, S8): every check on its
/// own world, so none leans on another's.
pub(crate) fn skill_uses() -> Vec<(&'static str, Result<String, String>)> {
    use crate::world::locks::lines;
    let disarm = |seat: u8, index: u32| (Seat(seat), Action::Disarm(index));
    let held = crate::traps::DISARM_MS / 8 + 5;
    let mut checks = Vec::new();
    let mut run = |name: &'static str, test: &dyn Fn() -> Result<(bool, String), String>| {
        checks.push((
            name,
            match test() {
                Ok((ok, what)) => check(ok, what),
                Err(why) => Err(why),
            },
        ));
    };
    // Awareness 4 at 5 m from a DC 20 mine finds it within a second (a
    // d10 of 6 or more in ten tries); the party sees it and is told.
    run("detect_party_sees", &|| {
        let mut world = world_for("probe_sprung", skilled(4, 0), 1)?;
        let seen = stretch(&mut world, 1, 125, NEAR_MINE, &[]);
        let bits = trap_bits(&seen.last, MINE);
        let told = seen
            .notices
            .iter()
            .any(|(_, notice)| matches!(notice, Notice::TrapSeen { name: 1281 }));
        let kept = world
            .script_state()
            .traps
            .values()
            .any(|kept| !kept.detected_by.is_empty());
        Ok((
            bits.is_some_and(|bits| bits & trap::PARTY_SEES != 0) && told && kept,
            format!("bits {bits:?}, told {told}, kept {kept}"),
        ))
    });
    // The party sees a mine of a faction friendly to it without detecting
    // it. The player has Awareness 0 and stands far off. This is how the
    // original shows the militia's minefield at TSL's Khoonda. When the
    // mine's faction turns hostile, the mine is hidden again. Once the
    // party has detected it, the mine is seen whatever its faction.
    run("friendly_mine_seen", &|| {
        let mut world = friendly_mine_world(skilled(0, 0))?;
        let friendly = stretch(&mut world, 1, 3, AWAY, &[]);
        let id = mine_id(&friendly.last)?;
        let player = friendly
            .last
            .entities
            .iter()
            .find(|entity| matches!(entity.kind, crate::Kind::Avatar(_)))
            .map(|entity| entity.id.0)
            .ok_or("no player")?;
        let told = friendly
            .notices
            .iter()
            .any(|(_, notice)| matches!(notice, Notice::TrapSeen { .. }));
        keep_faction(&mut world, id, HOSTILE_1);
        let hostile = stretch(&mut world, 4, 3, AWAY, &[]);
        let mut state = world.script_state().clone();
        state.traps.entry(id).or_default().detected_by.push(player);
        world.set_script_state(state);
        let detected = stretch(&mut world, 7, 3, AWAY, &[]);
        let sees = |ran: &Stretch| {
            trap_bits(&ran.last, MINE).is_some_and(|bits| bits & trap::PARTY_SEES != 0)
        };
        let (friendly, hostile, detected) = (sees(&friendly), sees(&hostile), sees(&detected));
        Ok((
            friendly && !told && !hostile && detected,
            format!("friendly {friendly} (told {told}), hostile {hostile}, detected {detected}"),
        ))
    });
    // The party sees a mine of its own faction without detecting it.
    run("own_faction_mine_seen", &|| {
        let mut world = world_shaped("probe_sprung", skilled(0, 0), 1, 15, |data| {
            if let Some(Placement::Own(mine)) = data.placements.get_mut(MINE as usize) {
                mine.faction = PLAYER;
            }
        })?;
        let ran = stretch(&mut world, 1, 3, AWAY, &[]);
        let bits = trap_bits(&ran.last, MINE);
        Ok((
            bits.is_some_and(|bits| bits & trap::PARTY_SEES != 0),
            format!("bits {bits:?}"),
        ))
    });
    // A creature of the trap's faction never looks for its own traps.
    run("own_faction_skips", &|| {
        let mut world = world_for("probe_sprung", skilled(0, 0), 1)?;
        let ran = stretch(&mut world, 1, 125, AWAY, &[]);
        let ally = ran
            .last
            .entities
            .iter()
            .find(|entity| matches!(entity.kind, crate::Kind::Object(_, ALLY)))
            .map(|entity| entity.id.0)
            .ok_or("no ally")?;
        let ally_found = world
            .script_state()
            .traps
            .values()
            .any(|kept| kept.detected_by.contains(&ally));
        Ok((!ally_found, format!("ally found one: {ally_found}")))
    });
    // Demolitions 2 out of combat takes 20: 22 against 20; 4.5 s later the
    // mine is gone and its OnDisarm ran.
    run("disarm_done", &|| {
        let mut world = world_for("probe_sprung", skilled(0, 2), 1)?;
        mark(&mut world, MINE, trap::PARTY_SEES);
        let done = stretch(&mut world, 1, held, BY_MINE, &[disarm(0, MINE)]);
        let line = checked(&done.notices, lines::DISARM_MINE);
        Ok((
            line == Some((None, true))
                && said(&done.notices, "disarmed")
                && trap_bits(&done.last, MINE).is_none(),
            format!("{line:?}, gone {}", trap_bits(&done.last, MINE).is_none()),
        ))
    });
    // Its user plays KOTOR's disarm animation for the use's 4.5 s.
    run("disarm_plays_animation", &|| {
        let mut world = world_for("probe_sprung", skilled(0, 2), 1)?;
        mark(&mut world, MINE, trap::PARTY_SEES);
        let begun = stretch(&mut world, 1, 5, BY_MINE, &[disarm(0, MINE)]);
        let acting = begun
            .last
            .entities
            .iter()
            .find(|entity| matches!(entity.kind, crate::Kind::Avatar(_)))
            .and_then(|entity| entity.fighter)
            .and_then(|fighter| fighter.acting);
        Ok((
            acting.is_some_and(|acting| {
                acting.animation == crate::traps::animations::DISARM
                    && u64::from(acting.ms) == crate::traps::DISARM_MS
            }),
            format!("{acting:?}"),
        ))
    });
    // Walking off before it is done ends it: no check, the mine stays.
    run("disarm_cancelled_by_moving", &|| {
        let mut world = world_for("probe_sprung", skilled(0, 2), 1)?;
        mark(&mut world, MINE, trap::PARTY_SEES);
        let begun = stretch(&mut world, 1, 100, BY_MINE, &[disarm(0, MINE)]);
        let after = stretch(&mut world, 101, held, AWAY, &[]);
        let line = checked(&after.notices, lines::DISARM_MINE)
            .or(checked(&begun.notices, lines::DISARM_MINE));
        Ok((
            line.is_none() && trap_bits(&after.last, MINE).is_some(),
            format!("{line:?}"),
        ))
    });
    // A mine the party has not found, and a soldier with no Demolitions:
    // refused.
    run("disarm_needs_detection", &|| {
        let mut world = world_for("probe_sprung", skilled(0, 2), 1)?;
        let tried = stretch(&mut world, 1, 10, BY_MINE, &[disarm(0, MINE)]);
        Ok((refused(&tried.notices, 0), format!("{:?}", tried.notices)))
    });
    run("disarm_needs_ranks", &|| {
        let mut world = world_for("probe_sprung", skilled(0, 0), 1)?;
        mark(&mut world, MINE, trap::PARTY_SEES);
        let tried = stretch(&mut world, 1, 10, BY_MINE, &[disarm(0, MINE)]);
        Ok((refused(&tried.notices, 0), format!("{:?}", tried.notices)))
    });
    // The party may disarm only a mine hostile to it, by the mine's real
    // faction, as the original offers "disable mine" only on such a mine.
    // A seen mine of the hostile faction carries `trap::HOSTILE`. When its
    // kept faction becomes the party's, as a mine the party laid or a
    // script made for the party keeps its maker's, the bit goes, though the
    // template's faction is still hostile. Disarming it then is refused and
    // the mine stays.
    run("disarm_only_hostile", &|| {
        let mut world = world_for("probe_sprung", skilled(0, 2), 1)?;
        mark(&mut world, MINE, trap::PARTY_SEES);
        let hostile = stretch(&mut world, 1, 3, AWAY, &[]);
        let marked = trap_bits(&hostile.last, MINE);
        keep_faction(&mut world, mine_id(&hostile.last)?, PLAYER);
        let own = stretch(&mut world, 4, 3, AWAY, &[]);
        let unmarked = trap_bits(&own.last, MINE);
        let tried = stretch(&mut world, 7, 10, BY_MINE, &[disarm(0, MINE)]);
        let line = checked(&tried.notices, lines::DISARM_MINE);
        let stays = trap_bits(&tried.last, MINE).is_some();
        let both = trap::PARTY_SEES | trap::HOSTILE;
        Ok((
            marked == Some(both)
                && unmarked == Some(trap::PARTY_SEES)
                && refused(&tried.notices, 0)
                && line.is_none()
                && stays,
            format!("hostile {marked:?}, own {unmarked:?}, check {line:?}, stays {stays}"),
        ))
    });
    // A mine of a faction friendly to the party, like the militia's mines
    // at TSL's Khoonda, is seen without the hostile bit. Disarming it is
    // refused. Recovering it works: Demolitions 12 out of combat, with the
    // roll `interaction.checks.taken` gives, beats its recover DC, and the
    // party holds its kit.
    run("friendly_mine_recovered_not_disarmed", &|| {
        let mut world = friendly_mine_world(skilled(0, 12))?;
        let tried = stretch(&mut world, 1, 10, BY_MINE, &[disarm(0, MINE)]);
        let bits = trap_bits(&tried.last, MINE);
        let refused_disarm = refused(&tried.notices, 0);
        let done = stretch(
            &mut world,
            11,
            held,
            BY_MINE,
            &[(Seat(0), Action::Recover(MINE))],
        );
        let kit = world
            .script_state()
            .items
            .values()
            .any(|item| item.holder == PARTY && item.template == "g_i_trapkit004");
        let line = checked(&done.notices, lines::RECOVER_MINE);
        Ok((
            bits == Some(trap::PARTY_SEES)
                && refused_disarm
                && line == Some((None, true))
                && kit
                && trap_bits(&done.last, MINE).is_none(),
            format!("bits {bits:?}, disarm refused {refused_disarm}, recover {line:?}, kit {kit}"),
        ))
    });
    // Recovering asks 30: Demolitions 12 takes 20 to 32; the mine goes
    // without its OnDisarm, the party holds its kit.
    run("recover_gives_kit", &|| {
        let mut world = world_for("probe_sprung", skilled(0, 12), 1)?;
        mark(&mut world, MINE, trap::PARTY_SEES);
        let done = stretch(
            &mut world,
            1,
            held,
            BY_MINE,
            &[(Seat(0), Action::Recover(MINE))],
        );
        let kit = world
            .script_state()
            .items
            .values()
            .any(|item| item.holder == PARTY && item.template == "g_i_trapkit004");
        let line = checked(&done.notices, lines::RECOVER_MINE);
        Ok((
            line == Some((None, true))
                && kit
                && !said(&done.notices, "disarmed")
                && trap_bits(&done.last, MINE).is_none(),
            format!("{line:?}, kit {kit}"),
        ))
    });
    // Two seats on one mine in one step: the lower seat's; the other is
    // refused.
    run("two_seats_lower_first", &|| {
        let mut world = world_for("probe_sprung", skilled(0, 2), 2)?;
        mark(&mut world, MINE, trap::PARTY_SEES);
        let done = stretch(
            &mut world,
            1,
            held,
            BY_MINE,
            &[disarm(0, MINE), disarm(1, MINE)],
        );
        let line = checked(&done.notices, lines::DISARM_MINE);
        Ok((
            refused(&done.notices, 1) && line == Some((None, true)),
            format!("{line:?}"),
        ))
    });
    // A DC past 35 never yields, and 20 + 1 falls more than 10 short of 40:
    // the trap springs on whoever tried.
    run("hopeless_disarm_springs", &|| {
        let mut world = world_for("probe_sprung", skilled(0, 1), 1)?;
        mark(&mut world, DEEP, trap::PARTY_SEES);
        let done = stretch(&mut world, 1, held, BY_DEEP, &[disarm(0, DEEP)]);
        let line = checked(&done.notices, lines::DISARM_MINE);
        Ok((
            line == Some((None, false)) && said(&done.notices, "sprung"),
            format!("{line:?}"),
        ))
    });
    checks
}

/// The use menu's choices on a trap (S7, S8) and the actions on the wire.
pub(crate) fn choices() -> Vec<(&'static str, Result<String, String>)> {
    use crate::target::{Choice, ask, choices};
    let facts = mine("mine", MINE_AT, "", &[]);
    let seen = crate::snapshot::ObjectState {
        trap: trap::PARTY_SEES | trap::HOSTILE,
        ..crate::snapshot::ObjectState::default()
    };
    // A mine the party sees that is not hostile to it: the party's own, or
    // the militia's at TSL's Khoonda.
    let friendly = crate::snapshot::ObjectState {
        trap: trap::PARTY_SEES,
        ..crate::snapshot::ObjectState::default()
    };
    let offer = |state, recover: Option<bool>| {
        let demolitions = recover.map(|recover| crate::target::Demolitions {
            recover,
            lock_mine: false,
        });
        choices(
            ObjectKind::Trigger,
            &facts,
            state,
            true,
            false,
            None,
            demolitions,
        )
    };
    let offered = offer(seen, Some(true));
    let no_kit = offer(seen, Some(false));
    let unseen = offer(crate::snapshot::ObjectState::default(), Some(true));
    let not_hostile = offer(friendly, Some(true));
    // K1 lists neither for a character with no ranks in Demolitions.
    let untrained = offer(seen, None);
    let wire = [Action::Disarm(7), Action::Recover(7)]
        .iter()
        .all(|action| Action::from_bytes(&action.to_bytes()).as_ref() == Ok(action));
    // A walk to disarm or recover stops more than half a metre outside the
    // trap's circle (a run's stop slides on; `mine_walk` walks it) and
    // within the use's reach: it never walks onto the mine.
    let stands = [Choice::Disarm, Choice::Recover].map(|choice| {
        let stand =
            crate::target::Spot::plain([0.0; 3], choice, ObjectKind::Trigger).stand_off(choice);
        stand > crate::traps::RADIUS_M + 0.5
            && stand < crate::target::reach(choice, ObjectKind::Trigger)
    });
    vec![
        (
            "trap_choices",
            check(
                offered == [Choice::Disarm, Choice::Recover]
                    && no_kit == [Choice::Disarm]
                    && not_hostile == [Choice::Recover]
                    && unseen.is_empty()
                    && untrained.is_empty(),
                format!(
                    "{offered:?} {no_kit:?} not hostile {not_hostile:?} {unseen:?} untrained {untrained:?}"
                ),
            ),
        ),
        (
            "trap_asks",
            check(
                ask(Choice::Disarm, 7, ObjectKind::Trigger) == Some(Action::Disarm(7))
                    && ask(Choice::Recover, 7, ObjectKind::Trigger) == Some(Action::Recover(7))
                    && wire,
                format!("wire {wire}"),
            ),
        ),
        (
            "trap_walk_stands_off",
            check(stands == [true; 2], format!("{stands:?}")),
        ),
        ("skill_floats", skill_floats()),
    ]
}

/// What floats over a skill's user as its check ends, as K1's client
/// floats it (`locks::floats`, Q-0335).
fn skill_floats() -> Result<String, String> {
    use crate::world::locks::{floats, lines};
    let (disarm, security) = (lines::DISARM_MINE, lines::SECURITY);
    let (won, lost) = (Some(lines::SUCCESS), Some(lines::FAILURE));
    let (low, impossible) = (Some(lines::SKILL_TOO_LOW), Some(lines::IMPOSSIBLE));
    // The skill, the roll (none: taking 20), the DC, success, sprung; the
    // words floated.
    let cases = [
        ((disarm, None, 20, true, false), won),
        ((disarm, None, 30, false, false), low),
        ((disarm, None, 40, false, true), low),
        ((disarm, Some(5), 20, false, false), lost),
        ((disarm, Some(1), 30, false, true), None),
        ((security, None, 20, true, false), None),
        ((security, Some(3), 20, false, false), lost),
        ((security, None, 30, false, false), low),
        ((security, None, 60, false, false), impossible),
        ((lines::SET_MINE, None, 20, false, false), None),
    ];
    let wrong: Vec<usize> = (0..cases.len())
        .filter(|at| {
            let ((skill, roll, dc, success, sprung), floated) = cases[*at];
            floats(skill, roll, dc, success, sprung) != floated
        })
        .collect();
    check(wrong.is_empty(), format!("cases wrong: {wrong:?}"))
}

/// Where the player lays mines: clear of the probe's traps.
const LAY_AT: [f32; 2] = [-8.0, 0.0];

/// Gives the party `count` minor frag kits.
fn give_kits(world: &mut crate::world::SimWorld, count: u16) {
    give(world, "g_i_trapkit004", count);
}

/// Gives the party `count` items of `template`.
fn give(world: &mut crate::world::SimWorld, template: &str, count: u16) {
    let mut state = world.script_state().clone();
    let catalog = world
        .level()
        .scripts()
        .map(|library| library.items().clone());
    if let Some(catalog) = catalog {
        state.make_item(&catalog, template, PARTY, count, None);
    }
    world.set_script_state(state);
}

/// A deadlier kit than the probe's minor frag kit, of `traps.2da` row
/// `DEADLY_ROW`, which `with_deadly_row` adds.
const DEADLY_KIT: &str = "probe_deadly_kit";
const DEADLY_ROW: u8 = 5;

/// Adds `DEADLY_ROW` to the probe's `traps.2da`, set against 25.
fn with_deadly_row(data: &mut crate::module::ModuleData) {
    let minor = data.traps[3].clone();
    data.traps
        .resize(usize::from(DEADLY_ROW) + 1, TrapRow::default());
    data.traps[usize::from(DEADLY_ROW)] = TrapRow {
        label: "PROBE_DEADLY".into(),
        set_dc: 25,
        kit: DEADLY_KIT.into(),
        ..minor
    };
}

/// The kit the power wheel shows for the player's character in `snapshot`,
/// as the HUD reads it (`game::hud::laid_kit`).
fn shown_kit(
    world: &crate::world::SimWorld,
    snapshot: &crate::Snapshot,
) -> Option<crate::traps::LaidKit> {
    let me = (snapshot.entities.iter())
        .find(|entity| entity.kind == crate::Kind::Avatar(crate::PcSlot(0)))?;
    let sheets = (me.sheet.as_ref()?, me.fighter.as_ref()?);
    let (goods, now) = (&snapshot.goods, snapshot.time_ms);
    super::next_kit(goods, world.level(), sheets, now, &rules::DEFAULTS)
}

/// `steps` steps at `at`, the lay key pressed on the first (held one step);
/// the ally at `ally`.
fn lay_stretch(
    world: &mut crate::world::SimWorld,
    from: u64,
    steps: u64,
    at: [f32; 2],
    ally: [f32; 2],
) -> Stretch {
    let mut notices = Vec::new();
    let mut last = None;
    for tick in from..from + steps {
        place(world, at, ally);
        let mut input = TickInput::default();
        if tick == from {
            input.insert(
                Seat(0),
                crate::Command {
                    buttons: crate::buttons::LAY_MINE,
                    ..crate::Command::default()
                },
            );
        }
        last = Some(crate::step(world, tick, &input, 8, StepReason::Authority));
        notices.extend(world.take_notices());
    }
    Stretch {
        notices,
        last: last.unwrap_or_else(|| world.snapshot()),
    }
}

/// A run before a mine is laid: its name, where the player starts (clear
/// of the probe's traps), how many steps it runs forward (+y, the way it
/// faces), and whether the forward key stays down after the lay key's
/// press.
type Run = (&'static str, [f32; 2], u64, bool);

const RUNS: [Run; 3] = [
    ("open floor, forward kept down", [5.0, -5.0], 100, true),
    ("open floor, forward let go", [5.0, -5.0], 100, false),
    // The player runs into the walkmesh's edge and slides along it. With
    // the forward key let go at the press, what is left of the run carried
    // it more than `STAY_M` and broke the lay off.
    (
        "into the floor's edge, forward let go",
        [-7.0, 4.5],
        150,
        false,
    ),
];

/// The player makes `run` and then presses the lay key, as the action bar
/// or the power wheel sends it. Returns what the `steps` steps after the
/// press saw, how far the player ran before the press, and how far it went
/// from where it pressed the key (metres).
fn run_and_lay(
    world: &mut crate::world::SimWorld,
    steps: u64,
    (_, start, run_steps, keep_running): Run,
) -> (Stretch, f32, f32) {
    place(world, start, ALLY_AT);
    let from = floor_at(start);
    let me = |snapshot: &crate::Snapshot| {
        snapshot
            .entities
            .iter()
            .find(|entity| entity.kind == crate::Kind::Avatar(crate::PcSlot(0)))
            .map_or([0.0; 3], |entity| entity.position)
    };
    let mut pressed_at = None;
    let mut notices = Vec::new();
    let mut last = world.snapshot();
    for tick in 1..=run_steps + steps {
        let mut input = TickInput::default();
        let running = tick <= run_steps || keep_running;
        let command = crate::Command {
            forward: if running { 127 } else { 0 },
            buttons: if tick == run_steps + 1 {
                crate::buttons::LAY_MINE
            } else {
                0
            },
            ..crate::Command::default()
        };
        input.insert(Seat(0), command);
        if tick == run_steps + 1 {
            pressed_at = Some(me(&last));
        }
        last = crate::step(world, tick, &input, 8, StepReason::Authority);
        notices.extend(world.take_notices());
    }
    let distance = |at: Option<[f32; 3]>, to: [f32; 3]| {
        at.map_or(0.0, |at| crate::math::flat_distance(at, to))
    };
    let ran = distance(pressed_at, from);
    let moved = distance(pressed_at, me(&last));
    (Stretch { notices, last }, ran, moved)
}

/// The laid mines in `snapshot`: their numbers.
fn laid(world: &crate::world::SimWorld, snapshot: &crate::Snapshot) -> Vec<u32> {
    let instances = crate::Instances::in_snapshot(world.level(), snapshot);
    snapshot
        .entities
        .iter()
        .filter_map(|entity| match entity.kind {
            crate::Kind::Object(ObjectKind::Trigger, index) => Some(index),
            _ => None,
        })
        .filter(|index| {
            instances
                .made_from(*index)
                .is_some_and(|made| crate::traps::laid_row(&made.template).is_some())
        })
        .collect()
}

/// Laying mines (S9).
pub(crate) fn laying() -> Vec<(&'static str, Result<String, String>)> {
    use crate::world::locks::lines;
    let lay_ms = crate::traps::LAY_MS / 8 + 5;
    let mut checks = Vec::new();
    let mut run = |name: &'static str, test: &dyn Fn() -> Result<(bool, String), String>| {
        checks.push((
            name,
            match test() {
                Ok((ok, what)) => check(ok, what),
                Err(why) => Err(why),
            },
        ));
    };
    // Demolitions 3 out of combat takes 20: 23 against 15; the mine at the
    // player's feet, seen by the party, its DCs 20 + 23, the kit used.
    run("lay_mine", &|| {
        let mut world = world_for("probe_sprung", skilled(0, 3), 1)?;
        give_kits(&mut world, 1);
        let done = lay_stretch(&mut world, 1, lay_ms, LAY_AT, ALLY_AT);
        let mines = laid(&world, &done.last);
        let bits = mines
            .first()
            .and_then(|index| trap_bits(&done.last, *index));
        let kept = world
            .script_state()
            .traps
            .values()
            .find_map(|kept| kept.laid.zip(kept.creator));
        let kit_left = world
            .script_state()
            .items
            .values()
            .any(|item| item.template == "g_i_trapkit004");
        let line = checked(&done.notices, lines::SET_MINE);
        Ok((
            mines.len() == 1
                && bits.is_some_and(|bits| bits & trap::PARTY_SEES != 0)
                && kept.is_some_and(|(laid, _)| laid.detect_dc == 43 && laid.disarm_dc == 43)
                && !kit_left
                && line == Some((None, true)),
            format!("{mines:?} bits {bits:?} kept {kept:?} kit left {kit_left} {line:?}"),
        ))
    });
    // Every mine laid sends the module one "item lost" event, as in the
    // original. This holds when kits are left in the stack, and when the
    // last kit is used up. TSL's Khoonda counts its minefields on it.
    for (name, kits) in [("lay_tells_module", 3), ("lay_last_kit_tells_module", 1)] {
        run(name, &move || {
            let mut world = world_shaped("probe_sprung", skilled(0, 3), 1, 15, |data| {
                (data.module_scripts).push(("Mod_OnUnAqreItem".into(), "probe_lost".into()));
            })?;
            give_kits(&mut world, kits);
            let done = lay_stretch(&mut world, 1, lay_ms, LAY_AT, ALLY_AT);
            let told = (done.notices.iter())
                .filter(|(_, notice)| matches!(notice, Notice::Said(said) if said == "lost"))
                .count();
            let mines = laid(&world, &done.last).len();
            Ok((
                mines == 1 && told == 1,
                format!("{mines} laid, told {told}"),
            ))
        });
    }
    // A hostile walking onto it springs it; so after a snapshot and the
    // scripts' state are restored (a save's load).
    run("laid_springs_on_hostile", &|| {
        let mut world = world_for("probe_sprung", skilled(0, 3), 1)?;
        give_kits(&mut world, 1);
        lay_stretch(&mut world, 1, lay_ms, LAY_AT, ALLY_AT);
        let walked = stretch_with(&mut world, 1 + lay_ms, 10, AWAY, LAY_AT);
        Ok((
            said(&walked.notices, "sprung"),
            format!("{:?}", walked.notices),
        ))
    });
    run("laid_survives_snapshot", &|| {
        let mut world = world_for("probe_sprung", skilled(0, 3), 1)?;
        give_kits(&mut world, 1);
        let done = lay_stretch(&mut world, 1, lay_ms, LAY_AT, ALLY_AT);
        let state = world.script_state().clone();
        let mut again = crate::world::SimWorld::from_snapshot(&done.last, world.level().clone())
            .map_err(|error| error.to_string())?;
        again.set_script_state(state);
        let walked = stretch_with(&mut again, 1 + lay_ms, 10, AWAY, LAY_AT);
        Ok((
            said(&walked.notices, "sprung"),
            format!("{:?}", walked.notices),
        ))
    });
    // Fifteen laid, the sixteenth refused.
    run("lay_cap", &|| {
        let mut world = world_for("probe_sprung", skilled(0, 3), 1)?;
        give_kits(&mut world, 16);
        let mut tick = 1;
        for _ in 0..crate::traps::LAID_MOST {
            lay_stretch(&mut world, tick, lay_ms, LAY_AT, ALLY_AT);
            tick += lay_ms;
        }
        let refused_now = lay_stretch(&mut world, tick, lay_ms, LAY_AT, ALLY_AT);
        let mines = laid(&world, &refused_now.last).len();
        Ok((
            mines == crate::traps::LAID_MOST && refused(&refused_now.notices, 0),
            format!("{mines} laid"),
        ))
    });
    // A row set against 40: Demolitions 3 takes 20 to 23, short by 17 out
    // of combat: nothing laid, the kit kept (S9).
    run("lay_failed_keeps_kit", &|| {
        let mut world = world_set("probe_sprung", skilled(0, 3), 1, 40)?;
        give_kits(&mut world, 1);
        let done = lay_stretch(&mut world, 1, lay_ms, LAY_AT, ALLY_AT);
        let kept = world
            .script_state()
            .items
            .values()
            .any(|item| item.template == "g_i_trapkit004");
        let line = checked(&done.notices, lines::SET_MINE);
        Ok((
            laid(&world, &done.last).is_empty() && kept && line == Some((None, false)),
            format!("kit kept {kept}, {line:?}"),
        ))
    });
    // Demolitions 4 out of combat, with the roll `interaction.checks.taken`
    // gives, reaches the minor kit's set DC and not the deadly one's. The
    // party carries both. The wheel shows the minor kit, the lay sets it,
    // and the deadly kit is kept.
    run("lay_deadliest_settable", &|| {
        let mut world = world_shaped("probe_sprung", skilled(0, 4), 1, 15, with_deadly_row)?;
        give_kits(&mut world, 1);
        give(&mut world, DEADLY_KIT, 1);
        let before = stretch(&mut world, 1, 1, LAY_AT, &[]).last;
        let shown = shown_kit(&world, &before).map(|kit| kit.template);
        let done = lay_stretch(&mut world, 2, lay_ms, LAY_AT, ALLY_AT);
        let left = |template: &str| {
            (world.script_state().items.values()).any(|item| item.template == template)
        };
        let (minor_left, deadly_left) = (left("g_i_trapkit004"), left(DEADLY_KIT));
        let line = checked(&done.notices, lines::SET_MINE);
        Ok((
            shown.as_deref() == Some("g_i_trapkit004")
                && laid(&world, &done.last).len() == 1
                && !minor_left
                && deadly_left
                && line == Some((None, true)),
            format!(
                "shown {shown:?}, minor left {minor_left}, deadly left {deadly_left}, {line:?}"
            ),
        ))
    });
    // With Demolitions 4, the party carrying only the deadly kit: the wheel
    // shows it, and the lay tries it and fails, the kit kept.
    run("lay_none_settable", &|| {
        let mut world = world_shaped("probe_sprung", skilled(0, 4), 1, 15, with_deadly_row)?;
        give(&mut world, DEADLY_KIT, 1);
        let before = stretch(&mut world, 1, 1, LAY_AT, &[]).last;
        let shown = shown_kit(&world, &before).map(|kit| kit.template);
        let done = lay_stretch(&mut world, 2, lay_ms, LAY_AT, ALLY_AT);
        let line = checked(&done.notices, lines::SET_MINE);
        Ok((
            shown.as_deref() == Some(DEADLY_KIT)
                && laid(&world, &done.last).is_empty()
                && line == Some((None, false)),
            format!("shown {shown:?}, {line:?}"),
        ))
    });
    // Both games' mine menu lists each kit the party carries, and the player
    // lays the one they choose (#1184). With Demolitions 10 the player can
    // set both kits, so with no pick the wheel shows the deadly kit. A pick
    // of a row the party carries no kit of changes nothing. A pick of the
    // minor kit (`Action::PickMine`) makes the wheel show it, a saved
    // snapshot keeps the pick, and the lay sets the minor kit and keeps the
    // deadly one. Once the picked kit is used up, the wheel shows the deadly
    // kit again.
    run("lay_picked_kit", &|| {
        let mut world = world_shaped("probe_sprung", skilled(0, 10), 1, 15, with_deadly_row)?;
        give_kits(&mut world, 1);
        give(&mut world, DEADLY_KIT, 1);
        let mut shown_after = |tick, acts: &[(Seat, Action)]| {
            let last = stretch(&mut world, tick, 1, LAY_AT, acts).last;
            shown_kit(&world, &last).map(|kit| kit.template)
        };
        let pick = |row| [(Seat(0), Action::PickMine { row })];
        let unpicked = shown_after(1, &[]);
        let stray = shown_after(2, &pick(4));
        let picked = shown_after(3, &pick(3));
        let saved = world.snapshot();
        let loaded = crate::Snapshot::decode(&saved.encode()).map_err(|error| error.to_string())?;
        let kept = shown_kit(&world, &loaded).map(|kit| kit.template);
        let done = lay_stretch(&mut world, 4, lay_ms, LAY_AT, ALLY_AT);
        let left = |template: &str| {
            (world.script_state().items.values()).any(|item| item.template == template)
        };
        let (minor_left, deadly_left) = (left("g_i_trapkit004"), left(DEADLY_KIT));
        let line = checked(&done.notices, lines::SET_MINE);
        let after = shown_kit(&world, &done.last).map(|kit| kit.template);
        let deadly = Some(DEADLY_KIT);
        Ok((
            unpicked.as_deref() == deadly
                && stray.as_deref() == deadly
                && picked.as_deref() == Some("g_i_trapkit004")
                && kept == picked
                && laid(&world, &done.last).len() == 1
                && !minor_left
                && deadly_left
                && line == Some((None, true))
                && after.as_deref() == deadly,
            format!(
                "shown {unpicked:?}, after a stray pick {stray:?}, picked {picked:?}, \
                 loaded {kept:?}, minor left {minor_left}, deadly left {deadly_left}, \
                 {line:?}, after the lay {after:?}"
            ),
        ))
    });
    // No kit: refused, nothing laid.
    run("lay_no_kit", &|| {
        let mut world = world_for("probe_sprung", skilled(0, 3), 1)?;
        let done = lay_stretch(&mut world, 1, lay_ms, LAY_AT, ALLY_AT);
        Ok((
            refused(&done.notices, 0) && laid(&world, &done.last).is_empty(),
            format!("{:?}", done.notices),
        ))
    });
    checks.push(("lay_while_running", lay_while_running()));
    checks
}

/// A mine laid at a run (`RUNS`). The character stops where the lay key is
/// pressed, whether the forward key stays down or goes up, and the mine is
/// laid. The power wheel's probes run this too.
pub fn lay_while_running() -> Result<String, String> {
    let mut wrong = Vec::new();
    for run in RUNS {
        // The player runs only on a floor the level's walkmesh covers.
        let floor = crate::world::uses::probes::floor_nav(&[[-7.5, 7.5]]);
        let level = trap_level("probe_sprung", 15, |_| {})?.with_nav(floor);
        let mut world = world_on(level, skilled(0, 3), 1)?;
        give_kits(&mut world, 1);
        let steps = crate::traps::LAY_MS / 8 + 5;
        let (done, ran, moved) = run_and_lay(&mut world, steps, run);
        let mines = laid(&world, &done.last).len();
        if ran < 0.5 || mines != 1 || moved > super::STAY_M {
            wrong.push(format!(
                "{}: ran {ran:.2} m, then {moved:.2} m, {mines} mines",
                run.0
            ));
        }
    }
    check(
        wrong.is_empty(),
        format!("{} runs, wrong {wrong:?}", RUNS.len()),
    )
}

/// The companion's template in the led probes.
const COMPANION: &str = "probe_companion";

/// `world_for` with one companion in the party, standing at `LAY_AT` and
/// leading it for seat 0 (`world::lent`). The companion has 2 ranks in
/// Stealth, 3 in Demolitions and a stealth unit. The player's own character
/// has no ranks in either skill and no unit, so a key that acts through the
/// wrong body is refused. The world and the companion's object number.
fn led_world() -> Result<(crate::world::SimWorld, u32), String> {
    use crate::combat::sheet::{flags, skills};
    let mut sheet = skilled(0, 3);
    sheet.skills[skills::STEALTH] = 2;
    sheet.flags |= flags::STEALTH_UNIT;
    led_world_with(sheet, skilled(0, 0), None)
}

/// `led_world` with the companion's sheet `companion`, the player's
/// `player`, and the module's game `game` where one is given.
fn led_world_with(
    companion: Sheet,
    player: Sheet,
    game: Option<&str>,
) -> Result<(crate::world::SimWorld, u32), String> {
    let number = std::cell::Cell::new(0);
    let mut world = world_shaped("probe_sprung", player, 1, 15, |data| {
        number.set(data.placements.len() as u32);
        data.placements.push(Placement::Own(ObjectData::creature(
            COMPANION,
            COMPANION,
            floor_at(LAY_AT),
            companion,
        )));
        if let Some(game) = game {
            data.game = game.into();
        }
    })?;
    let number = number.get();
    let mut start = world.snapshot();
    let mut state = world.script_state().clone();
    let entity = start
        .entities
        .iter_mut()
        .find(|entity| entity.kind == crate::Kind::Object(ObjectKind::Creature, number))
        .ok_or("no companion")?;
    let fighter = entity
        .fighter
        .as_mut()
        .ok_or("a companion without a fight")?;
    fighter.mind.leader = Some(Seat(0));
    fighter.faction = Some(PLAYER);
    state.party.available.insert(
        0,
        crate::script::party::Npc {
            template: COMPANION.to_string(),
            object: None,
            kept: None,
            template_data: None,
        },
    );
    if !state.party.join(0, entity.id.0) {
        return Err("the companion did not join".into());
    }
    state.party.leader = Some(0);
    let mut world = crate::world::SimWorld::from_snapshot(&start, world.level().clone())
        .map_err(|error| error.to_string())?;
    world.set_script_state(state);
    Ok((world, number))
}

/// `steps` steps from tick `from`, seat 0 pressing `button` on the first.
/// The player's own character is kept at `AWAY`.
fn led_stretch(world: &mut crate::world::SimWorld, from: u64, steps: u64, button: u16) -> Stretch {
    let mut notices = Vec::new();
    let mut last = None;
    for tick in from..from + steps {
        place(world, AWAY, ALLY_AT);
        let mut input = TickInput::default();
        let buttons = if tick == from { button } else { 0 };
        input.insert(
            Seat(0),
            crate::Command {
                buttons,
                ..crate::Command::default()
            },
        );
        last = Some(crate::step(world, tick, &input, 8, StepReason::Authority));
        notices.extend(world.take_notices());
    }
    Stretch {
        notices,
        last: last.unwrap_or_else(|| world.snapshot()),
    }
}

/// The skill keys of a seat that leads the party through a companion. The
/// stealth key and the lay-mine key act through the companion, its player
/// is told, and the companion stays in stealth once the player goes back to
/// their own character.
pub(crate) fn led() -> Vec<(&'static str, Result<String, String>)> {
    use crate::world::locks::lines;
    let lay_ms = crate::traps::LAY_MS / 8 + 5;
    let stealthed = |snapshot: &crate::Snapshot, number: u32| {
        snapshot
            .entities
            .iter()
            .find(|entity| entity.kind == crate::Kind::Object(ObjectKind::Creature, number))
            .and_then(|entity| entity.fighter)
            .is_some_and(|fighter| fighter.covert.stealth)
    };
    let told = |notices: &[(Seat, Notice)], line: u32| {
        notices
            .iter()
            .any(|(seat, notice)| seat.0 == 0 && *notice == Notice::Line(line))
    };
    let stealth = || -> Result<String, String> {
        let (mut world, number) = led_world()?;
        let pressed = led_stretch(&mut world, 1, 3, crate::buttons::STEALTH);
        let on = stealthed(&pressed.last, number);
        let line = told(&pressed.notices, lines::STEALTH_ON);
        // The player goes back to their own character.
        let mut state = world.script_state().clone();
        state.party.leader = None;
        world.set_script_state(state);
        let away = led_stretch(&mut world, 4, 10, 0);
        let kept = stealthed(&away.last, number);
        check(
            on && line && kept,
            format!(
                "stealthed {on}, told {line}, kept after the switch {kept}: {:?}",
                pressed.notices
            ),
        )
    };
    let lay = || -> Result<String, String> {
        let (mut world, number) = led_world()?;
        give_kits(&mut world, 1);
        let done = led_stretch(&mut world, 1, lay_ms, crate::buttons::LAY_MINE);
        let mines = laid(&world, &done.last);
        let by_companion = world.script_state().traps.values().any(|kept| {
            kept.laid.is_some()
                && kept.creator.is_some_and(|creator| {
                    done.last.entities.iter().any(|entity| {
                        entity.id.0 == creator
                            && entity.kind == crate::Kind::Object(ObjectKind::Creature, number)
                    })
                })
        });
        let line = checked(&done.notices, lines::SET_MINE);
        check(
            mines.len() == 1 && by_companion && line == Some((None, true)),
            format!(
                "{mines:?} laid, by the companion {by_companion}, {line:?}: {:?}",
                done.notices
            ),
        )
    };
    vec![
        ("led_companion_stealths", stealth()),
        ("led_companion_lays_mine", lay()),
    ]
}

/// Who walks onto the mine in a case of `immunities`.
#[derive(Clone, Copy)]
enum Walker {
    /// The player's own character, leading the party.
    Player,
    /// The companion, leading the party or not.
    Companion,
}

/// One case of the mine immunities: its name, the module's game, the feat
/// the player's own character has, the feat the companion has, whether the
/// companion leads the party, who walks onto the mine, and whether the mine
/// goes off.
type Immunity = (
    &'static str,
    &'static str,
    Option<u16>,
    Option<u16>,
    bool,
    Walker,
    bool,
);

/// The cases of `immunities`. A TSL mine spares a character with Mine
/// Immunity, and every party member while a leader with Point Guard leads.
/// Point Guard does nothing for the party while its owner does not lead.
/// K1's mines spring as before, whatever feat rows a character has.
const IMMUNITIES: [Immunity; 8] = {
    use crate::combat::sheet::feats::{MINE_IMMUNITY, POINT_GUARD};
    use Walker::{Companion, Player};
    let (mine, guard) = (Some(MINE_IMMUNITY), Some(POINT_GUARD));
    [
        ("no_feat_springs", "tsl", None, None, false, Companion, true),
        (
            "mine_immunity_spares",
            "tsl",
            mine,
            None,
            false,
            Player,
            false,
        ),
        (
            "mine_immunity_not_in_k1",
            "k1",
            mine,
            None,
            false,
            Player,
            true,
        ),
        (
            "point_guard_spares_party",
            "tsl",
            guard,
            None,
            false,
            Companion,
            false,
        ),
        (
            "point_guard_spares_leader",
            "tsl",
            None,
            guard,
            true,
            Companion,
            false,
        ),
        (
            "point_guard_only_leading",
            "tsl",
            None,
            guard,
            false,
            Companion,
            true,
        ),
        (
            "point_guard_not_in_k1",
            "k1",
            guard,
            None,
            false,
            Companion,
            true,
        ),
        (
            "point_guard_leader_only_k1",
            "k1",
            None,
            guard,
            true,
            Companion,
            true,
        ),
    ]
};

/// Whether the mine goes off (every player told of its explosion) as
/// `walker` stands on it for ten steps, the other kept away from it. `companion` is the companion's object number.
fn walks_onto_mine(world: &mut crate::world::SimWorld, companion: u32, walker: Walker) -> bool {
    let (player_at, companion_at) = match walker {
        Walker::Player => (MINE_AT, LAY_AT),
        Walker::Companion => (AWAY, MINE_AT),
    };
    let mut sprung = false;
    for tick in 1..=10 {
        place_with(world, player_at, companion, companion_at);
        crate::step(world, tick, &TickInput::default(), 8, StepReason::Authority);
        sprung |= world
            .take_notices()
            .iter()
            .any(|(_, notice)| matches!(notice, Notice::Explosion(_)));
    }
    sprung
}

/// Whether the mine goes off in one case: `player`'s and `companion`'s
/// sheets, the module's game `game`, the companion leading if `leads`.
fn sprung_on(
    game: &str,
    player: Sheet,
    companion: Sheet,
    leads: bool,
    walker: Walker,
) -> Result<bool, String> {
    let (mut world, number) = led_world_with(companion, player, Some(game))?;
    if !leads {
        let mut state = world.script_state().clone();
        state.party.leader = None;
        world.set_script_state(state);
    }
    Ok(walks_onto_mine(&mut world, number, walker))
}

/// The mine immunities (`world::traps::immune`): each case of `IMMUNITIES`,
/// and an immunity effect against traps worn by the player, which spares it
/// in K1 too.
pub(crate) fn immunities() -> Vec<(&'static str, Result<String, String>)> {
    let with = |feat: Option<u16>| {
        let sheet = skilled(0, 0);
        Sheet {
            feats: feat.map_or(sheet.feats, |feat| sheet.feats.with(feat)),
            ..sheet
        }
    };
    let mut checks: Vec<_> = IMMUNITIES
        .iter()
        .map(|&(name, game, player, companion, leads, walker, springs)| {
            let sprung = sprung_on(game, with(player), with(companion), leads, walker);
            (
                name,
                check(sprung == Ok(springs), format!("sprung {sprung:?}")),
            )
        })
        .collect();
    let mut worn = skilled(0, 0);
    worn.gear.immune |= 1 << crate::combat::force::crowd::immunity::TRAP;
    let worn = sprung_on("k1", worn, skilled(0, 0), false, Walker::Player);
    checks.push((
        "trap_immunity_effect_spares",
        check(worn == Ok(false), format!("sprung {worn:?}")),
    ));
    checks
}

/// Where the lock-mine probe's containers stand, by the gate.
const CHESTS_AT: [[f32; 2]; 5] = [
    [-1.2, 1.5],
    [-1.2, -1.5],
    [-2.2, 1.2],
    [-2.2, -1.2],
    [-3.2, 1.2],
];

/// The proving ground made TSL's, its gate locked (open DC 22, no trap),
/// four containers by it: locked against DC 20, locked against DC 21,
/// locked but `NotBlastable`, and unlocked; each runs `probe_unlocked` as
/// it is unlocked. The player is the soldier with Demolitions 10 and one
/// minor frag kit (blast strength 0).
fn lock_world() -> Result<crate::world::SimWorld, String> {
    use crate::module::{Lock, Opens, Toughness};
    let unlocked = || vec![("OnUnlock".to_string(), "probe_unlocked".to_string())];
    let mut world = world_shaped("probe_sprung", skilled(0, 10), 1, 15, |data| {
        data.game = "tsl".into();
        if let Some(Placement::Own(gate)) = data.placements.first_mut() {
            gate.trap = None;
            gate.opens = Opens::Locked;
            gate.lock = Some(Lock {
                open_dc: 22,
                ..Lock::default()
            });
            gate.scripts = unlocked();
        }
        let chest = |at: usize, dc: u8, opens, not_blastable| ObjectData {
            kind: ObjectKind::Placeable,
            container: true,
            opens,
            lock: Some(Lock {
                open_dc: dc,
                ..Lock::default()
            }),
            toughness: Toughness {
                not_blastable,
                ..Toughness::default()
            },
            scripts: unlocked(),
            ..ObjectData::unknown("chest", floor_at(CHESTS_AT[at]), 0.0)
        };
        data.placements.extend(
            [
                chest(0, 20, Opens::Locked, false),
                chest(1, 21, Opens::Locked, false),
                chest(2, 20, Opens::Locked, true),
                chest(3, 20, Opens::Yes, false),
            ]
            .map(Placement::Own),
        );
        // Written 28 like Peragus's doors, but of class 0 with modifier
        // -1: its difficulty is 20.
        let mut rated = chest(4, 28, Opens::Locked, false);
        if let Some(lock) = rated.lock.as_mut() {
            lock.rated = Some((0, -1));
        }
        data.placements.push(Placement::Own(rated));
    })?;
    give_kits(&mut world, 1);
    Ok(world)
}

/// The proving ground of `game` ("k1" or "tsl") with the gate locked
/// against DC 22 and untrapped. The player is a level 1 soldier with
/// Demolitions 12 and Security 10.
fn xp_world(game: &str) -> Result<crate::world::SimWorld, String> {
    use crate::combat::sheet::skills;
    use crate::module::{Lock, Opens};
    let mut sheet = skilled(0, 12);
    sheet.skills[skills::SECURITY] = 10;
    world_shaped("probe_sprung", sheet, 1, 15, |data| {
        data.game = game.into();
        if let Some(Placement::Own(gate)) = data.placements.first_mut() {
            gate.trap = None;
            gate.opens = Opens::Locked;
            gate.lock = Some(Lock {
                open_dc: 22,
                ..Lock::default()
            });
        }
    })
}

/// The party's XP after the player uses `action` from `at` for `steps`
/// steps in `game`, and the XP every player was told of.
fn xp_after(game: &str, action: Action, at: [f32; 2], steps: u64) -> Result<(i32, i32), String> {
    let mut world = xp_world(game)?;
    mark(&mut world, MINE, trap::PARTY_SEES);
    let done = stretch(&mut world, 1, steps, at, &[(Seat(0), action)]);
    let told = done
        .notices
        .iter()
        .map(|(_, notice)| match notice {
            Notice::Experience(gained) => *gained,
            _ => 0,
        })
        .sum();
    Ok((world.script_state().xp(PARTY), told))
}

/// Experience for mines and locks (`script::xp::SkillXp`). In TSL the
/// level 1 player gains 10 XP for disarming the DC 20 mine (10 times the
/// level, since 20 is under the level + 20), 15 XP for recovering it
/// (its recover DC of 30 makes it hard), and 10 XP for opening the DC 22
/// gate with Security (hard, 10 times the level). Every gain is told to
/// the players. In K1 the same disarm and unlock give nothing. At level 8
/// the rule gives 80 and 120 XP for a mine of DC 27 and 28, and 40 and 80
/// XP for a lock of DC 27 and 28.
pub(crate) fn experience() -> Vec<(&'static str, Result<String, String>)> {
    use crate::script::xp::SkillXp;
    let mine_steps = crate::traps::DISARM_MS / 8 + 5;
    let lock_steps = crate::world::locks::UNLOCK_MS / 8 + 5;
    let gained = |game: &str, action: Action, at, steps, expected: i32| {
        xp_after(game, action, at, steps).and_then(|(xp, told)| {
            check(
                xp == expected && told == expected,
                format!("party XP {xp}, told {told}"),
            )
        })
    };
    let unlock = || Action::Unlock {
        object: GATE,
        spike: None,
    };
    let worth = [
        SkillXp::Mine.worth(8, 27),
        SkillXp::Mine.worth(8, 28),
        SkillXp::Lock.worth(8, 27),
        SkillXp::Lock.worth(8, 28),
    ];
    vec![
        (
            "xp_tsl_disarm_mine",
            gained("tsl", Action::Disarm(MINE), BY_MINE, mine_steps, 10),
        ),
        (
            "xp_tsl_recover_mine",
            gained("tsl", Action::Recover(MINE), BY_MINE, mine_steps, 15),
        ),
        (
            "xp_tsl_unlock",
            gained("tsl", unlock(), BY_GATE, lock_steps, 10),
        ),
        (
            "xp_k1_disarm_mine_none",
            gained("k1", Action::Disarm(MINE), BY_MINE, mine_steps, 0),
        ),
        (
            "xp_k1_unlock_none",
            gained("k1", unlock(), BY_GATE, lock_steps, 0),
        ),
        (
            "xp_by_level_and_dc",
            check(worth == [80, 120, 40, 80], format!("{worth:?}")),
        ),
    ]
}

/// What a mine set on object `index` came to: the kit used, what its
/// setter was told ("blast" with success, "triggered" or "refused"),
/// whether `OnUnlock` ran, and the object locked and open after.
#[derive(Debug, PartialEq)]
struct Blasted {
    kit_used: bool,
    told: Option<&'static str>,
    on_unlock: bool,
    locked: bool,
    open: bool,
}

/// Which kit a mine on a lock is set with: the one the sim picks, the kit
/// item the party carries chosen from the menu, or an item that is not
/// one of the party's kits.
#[derive(Clone, Copy)]
enum Pick {
    Sim,
    Carried,
    NotCarried,
}

fn blasted(index: u32, pick: Pick) -> Result<Blasted, String> {
    use crate::world::locks::lines;
    let steps =
        (crate::traps::LAY_MS + crate::traps::BLAST_MS + crate::traps::OPEN_AFTER_MS) / 8 + 10;
    let mut world = lock_world()?;
    let carried = world
        .script_state()
        .items
        .iter()
        .find(|(_, item)| item.template == "g_i_trapkit004")
        .map(|(id, _)| *id);
    let kit = match pick {
        Pick::Sim => None,
        Pick::Carried => Some(carried.ok_or("no kit carried")?),
        Pick::NotCarried => Some(0),
    };
    let done = stretch(
        &mut world,
        1,
        steps,
        BY_GATE,
        &[(Seat(0), Action::Mine { object: index, kit })],
    );
    let told = done.notices.iter().find_map(|(_, notice)| match notice {
        Notice::Blast { success: true, .. } => Some("blast succeeded"),
        Notice::Blast { success: false, .. } => Some("blast failed"),
        Notice::Line(lines::MINE_TRIGGERED) => Some("triggered"),
        Notice::Line(lines::CANNOT_USE_SKILL) => Some("refused"),
        _ => None,
    });
    let instances = crate::Instances::in_snapshot(world.level(), &done.last);
    let opens = instances.get(index).ok_or("no such object")?.opens;
    let state = done
        .last
        .entities
        .iter()
        .find_map(|entity| match entity.kind {
            crate::Kind::Object(_, i) if i == index => entity.object,
            _ => None,
        })
        .ok_or("no state")?;
    Ok(Blasted {
        kit_used: !world
            .script_state()
            .items
            .values()
            .any(|item| item.template == "g_i_trapkit004"),
        told,
        on_unlock: said(&done.notices, "unlocked"),
        locked: state.locked(opens),
        open: state.state != 0,
    })
}

/// TSL's mines on locks (`world::traps::blasts`): set on the locked gate
/// it blasts it (20 + 10/2 against 22, line 128535), its `OnUnlock` runs and
/// it opens; on a container it blasts by a twentieth of Demolitions
/// (20 + 0: DC 20 is unlocked, DC 21 holds; the setter told "You triggered
/// a Mine!" either way); refused on a `NotBlastable` lock and an unlocked
/// one, the kit kept.
pub(crate) fn lock_mines() -> Vec<(&'static str, Result<String, String>)> {
    let first_chest = 6;
    let outcome = |kit_used, told, on_unlock, locked, open| Blasted {
        kit_used,
        told: Some(told),
        on_unlock,
        locked,
        open,
    };
    let cases = [
        (
            "lock_mine_door",
            GATE,
            Pick::Sim,
            outcome(true, "blast succeeded", true, false, true),
        ),
        (
            "lock_mine_door_kit_chosen",
            GATE,
            Pick::Carried,
            outcome(true, "blast succeeded", true, false, true),
        ),
        (
            "lock_mine_door_kit_not_carried",
            GATE,
            Pick::NotCarried,
            outcome(false, "refused", false, true, false),
        ),
        (
            "lock_mine_container",
            first_chest,
            Pick::Sim,
            outcome(true, "triggered", true, false, false),
        ),
        (
            "lock_mine_container_holds",
            first_chest + 1,
            Pick::Sim,
            outcome(true, "triggered", false, true, false),
        ),
        (
            "lock_mine_not_blastable",
            first_chest + 2,
            Pick::Sim,
            outcome(false, "refused", false, true, false),
        ),
        (
            "lock_mine_unlocked",
            first_chest + 3,
            Pick::Sim,
            outcome(false, "refused", false, false, false),
        ),
        (
            "lock_mine_rated_container",
            first_chest + 4,
            Pick::Sim,
            outcome(true, "triggered", true, false, false),
        ),
    ];
    cases
        .into_iter()
        .map(|(name, index, pick, want)| {
            let got = blasted(index, pick).map(|got| check(got == want, format!("{got:?}")));
            (name, got.and_then(|checked| checked))
        })
        .collect()
}

/// The mines that went off among `notices` (`Notice::Explosion`): each
/// one's `traps.2da` row and place (metres).
fn explosions(notices: &[(Seat, Notice)]) -> Vec<(u8, [f32; 3])> {
    notices
        .iter()
        .filter_map(|(_, notice)| match notice {
            Notice::Explosion(explosion) => Some((explosion.row, explosion.at())),
            _ => None,
        })
        .collect()
}

/// Where object `index` stands in `snapshot` (metres).
fn stands_at(snapshot: &crate::Snapshot, index: u32) -> Option<[f32; 3]> {
    snapshot
        .entities
        .iter()
        .find(|entity| matches!(entity.kind, crate::Kind::Object(_, i) if i == index))
        .map(|entity| entity.position)
}

/// Every mine that goes off is told once as an explosion
/// (`world::traps::explode`), with the mine's `traps.2da` row (3, the minor
/// frag mine) and its place. A floor mine the player walks onto explodes at
/// the middle of its square. A mine set on the gate explodes at the gate
/// when its blast opens the lock. A mine set on the DC 21 container explodes
/// at the container when its blast fails. A mine a script detonates
/// (`DetonateMine`, run here by the trapped gate as the player opens it)
/// explodes where it stood and is taken away.
pub(crate) fn exploding() -> Vec<(&'static str, Result<String, String>)> {
    let steps =
        (crate::traps::LAY_MS + crate::traps::BLAST_MS + crate::traps::OPEN_AFTER_MS) / 8 + 10;
    let one_at =
        |got: &[(u8, [f32; 3])], at: Option<[f32; 3]>| at.is_some_and(|at| got == [(3, at)]);
    // The middle of the probe mine's square.
    let mine_middle = |snapshot: &crate::Snapshot| {
        let outline = mine("mine", MINE_AT, "", &[]).geometry;
        stands_at(snapshot, MINE).map(|at| crate::traps::centre(&outline, at))
    };
    let sprung = world("probe_sprung").map(|mut world| {
        let at = mine_middle(&world.snapshot());
        let ran = stretch(&mut world, 1, 10, MINE_AT, &[]);
        (explosions(&ran.notices), at)
    });
    let on_lock = |index: u32| {
        lock_world().map(|mut world| {
            let at = stands_at(&world.snapshot(), index);
            let mine = [(
                Seat(0),
                Action::Mine {
                    object: index,
                    kit: None,
                },
            )];
            let ran = stretch(&mut world, 1, steps, BY_GATE, &mine);
            (explosions(&ran.notices), at)
        })
    };
    let scripted = world_shaped("probe_sprung", Sheet::dev_soldier(), 1, 15, |data| {
        if let Some(Placement::Own(gate)) = data.placements.first_mut() {
            gate.scripts = vec![("OnTrapTriggered".into(), "probe_detonate".into())];
        }
    })
    .map(|mut world| {
        let at = mine_middle(&world.snapshot());
        let open = Action::Use {
            object: GATE,
            verb: Verb::Open,
        };
        let ran = stretch(&mut world, 1, 10, BY_GATE, &[(Seat(0), open)]);
        let gone = trap_bits(&ran.last, MINE).is_none();
        (explosions(&ran.notices), at.filter(|_| gone))
    });
    let first_chest = 6;
    [
        ("explosion_sprung_mine", sprung),
        ("explosion_lock_blast_succeeds", on_lock(GATE)),
        ("explosion_lock_blast_fails", on_lock(first_chest + 1)),
        ("explosion_scripted_detonation", scripted),
    ]
    .into_iter()
    .map(|(name, ran)| {
        let checked =
            ran.and_then(|(got, at)| check(one_at(&got, at), format!("{got:?}, mine at {at:?}")));
        (name, checked)
    })
    .collect()
}

/// `stretch`, the ally at `ally`.
fn stretch_with(
    world: &mut crate::world::SimWorld,
    from: u64,
    steps: u64,
    at: [f32; 2],
    ally: [f32; 2],
) -> Stretch {
    let mut notices = Vec::new();
    let mut last = None;
    for tick in from..from + steps {
        place(world, at, ally);
        last = Some(crate::step(
            world,
            tick,
            &TickInput::default(),
            8,
            StepReason::Authority,
        ));
        notices.extend(world.take_notices());
    }
    Stretch {
        notices,
        last: last.unwrap_or_else(|| world.snapshot()),
    }
}

/// The trap and stealth XP routines (S15), asked by the door's script as
/// the player opens it.
pub(crate) fn routines() -> Vec<(&'static str, Result<String, String>)> {
    let ran = (|| -> Result<(Vec<String>, i32), String> {
        let mut world = world("probe_routines")?;
        let mut said = Vec::new();
        let mut xp = 0;
        for tick in 1..=10 {
            place(&mut world, BY_GATE, ALLY_AT);
            let mut input = TickInput::default();
            if tick == 1 {
                input.act(
                    Seat(0),
                    Action::Use {
                        object: GATE,
                        verb: Verb::Open,
                    },
                );
            }
            crate::step(&mut world, tick, &input, 8, StepReason::Authority);
            for (_, notice) in world.take_notices() {
                match notice {
                    Notice::Said(words) => said.push(words),
                    Notice::Experience(gained) => xp += gained,
                    _ => {}
                }
            }
        }
        Ok((said, xp))
    })();
    let expected = [
        "1", "3", "20", "20", "1", "0", "1", "1", "mine", "0", "100", "0", "0",
    ];
    vec![(
        "trap_and_stealth_routines",
        check(
            ran.as_ref()
                .is_ok_and(|(said, xp)| said == &expected && *xp == 100),
            format!("{ran:?}"),
        ),
    )]
}

/// The words the player was told, in order.
fn words(notices: &[(Seat, Notice)]) -> Vec<String> {
    notices
        .iter()
        .filter_map(|(_, notice)| match notice {
            Notice::Said(words) => Some(words.clone()),
            _ => None,
        })
        .collect()
}

/// Several things happening to one trap in one step, and the trap's own
/// faction as its script sees it.
pub(crate) fn races() -> Vec<(&'static str, Result<String, String>)> {
    let mut checks = Vec::new();
    let mut run = |name: &'static str, test: &dyn Fn() -> Result<(bool, String), String>| {
        checks.push((
            name,
            match test() {
                Ok((ok, what)) => check(ok, what),
                Err(why) => Err(why),
            },
        ));
    };
    // Two players coming into a one-shot mine in one step: it springs once.
    run("one_spring_per_step", &|| {
        let mut world = world_for("probe_sprung", Sheet::dev_soldier(), 2)?;
        let ran = stretch(&mut world, 1, 10, MINE_AT, &[]);
        let sprung = words(&ran.notices)
            .iter()
            .filter(|words| *words == "sprung")
            .count();
        Ok((sprung == 1, format!("sprung {sprung} times")))
    });
    // A recover done in the very step another player walks on: the
    // recover's (the kit, no spring), not both.
    run("recover_beats_walker", &|| {
        let mut world = world_for("probe_sprung", skilled(0, 12), 2)?;
        mark(&mut world, MINE, trap::PARTY_SEES);
        let mut notices = Vec::new();
        for tick in 1..=crate::traps::DISARM_MS / 8 + 20 {
            let due = world
                .script_state()
                .skill_uses
                .get(&0)
                .is_some_and(|used| used.until <= tick * 8);
            place_seats(&mut world, [BY_MINE, if due { MINE_AT } else { AWAY }]);
            let mut input = TickInput::default();
            if tick == 1 {
                input.act(Seat(0), Action::Recover(MINE));
            }
            crate::step(&mut world, tick, &input, 8, StepReason::Authority);
            notices.extend(world.take_notices());
        }
        let kit = world
            .script_state()
            .items
            .values()
            .any(|item| item.holder == PARTY && item.template == "g_i_trapkit004");
        let sprung = words(&notices).contains(&"sprung".to_string());
        Ok((kit && !sprung, format!("kit {kit}, sprung {sprung}")))
    });
    // The mine's script asks how the trap regards the player: its faction
    // is at war with the player's.
    run("regard_trap_faction", &|| {
        let mut world = world("probe_regard")?;
        let ran = stretch(&mut world, 1, 10, MINE_AT, &[]);
        let told = words(&ran.notices);
        Ok((told == ["1", "0", "0"], format!("{told:?}")))
    });
    // A mine the player laid is the player's faction's as its script runs
    // (sprung by a hostile): the player its friend.
    run("regard_laid_mine", &|| {
        let mut world = world_for("probe_regard", skilled(0, 3), 1)?;
        give_kits(&mut world, 1);
        let lay_ms = crate::traps::LAY_MS / 8 + 5;
        lay_stretch(&mut world, 1, lay_ms, LAY_AT, ALLY_AT);
        let walked = stretch_with(&mut world, 1 + lay_ms, 10, AWAY, LAY_AT);
        let told = words(&walked.notices);
        Ok((told == ["0", "1", "0"], format!("{told:?}")))
    });
    checks
}

/// Where a mine as K1 places them (an octagon of `traps::RADIUS_M`, the
/// hostile faction's) stands on the proving ground for the walk probes,
/// and its number (after the ground's two objects).
const WALKED_MINE_AT: [f32; 2] = [-3.5, -2.0];
const WALKED_MINE: u32 = 2;

/// The walks to disarm the mine (owner's playtest, 2026-10-30: "interacting
/// with mines is fiddly and sometimes leads to you detonating it"): where
/// the player starts, how many steps it runs forward first.
const MINE_WALKS: [(&str, [f32; 2], usize); 5] = [
    ("straight", [-3.5, 4.0], 0),
    ("angled", [-7.0, 3.5], 0),
    ("from_the_side", [-7.0, -2.0], 0),
    ("already_running", [-7.0, 1.0], 40),
    ("beside_it", [-3.5, 0.9], 0),
];

/// A walk to disarm the mine: the nearest the player came to its middle
/// (metres), whether it went off, and how the check went (`checked`).
struct MineWalk {
    nearest: f32,
    sprung: bool,
    check: Option<(Option<u8>, bool)>,
}

/// One choice of Disarm on the mine, as the target block does it (walked
/// to where out of reach, asked on arriving).
fn mine_walk(stand: [f32; 2], run_in: usize) -> Result<MineWalk, String> {
    use crate::world::locks::lines;
    use crate::world::uses::probes::{Choosing, walk_and_choose, walk_world};
    let ground = crate::determinism::proving_ground();
    let mut data = (**ground.module().ok_or("the ground has no module")?).clone();
    let octagon = (0..8)
        .map(|at| {
            let (sin, cos) = crate::math::sin_cos_deg(45.0 * at as f32);
            [
                crate::traps::RADIUS_M * cos,
                crate::traps::RADIUS_M * sin,
                0.0,
            ]
        })
        .collect();
    data.placements.push(Placement::Own(ObjectData {
        geometry: octagon,
        ..mine("mine", WALKED_MINE_AT, "", &[])
    }));
    data.traps = rows("", 15);
    let war = [usize::from(PLAYER), usize::from(HOSTILE_1)];
    data.repute = Repute {
        rows: (0..7)
            .map(|a| {
                (0..7)
                    .map(|b| match (a, b) {
                        _ if a == b => 100,
                        _ if war.contains(&a) && war.contains(&b) => 0,
                        _ => 50,
                    })
                    .collect()
            })
            .collect(),
    };
    let (kept, mut world) = walk_world(data, skilled(0, 4))?;
    mark(&mut world, WALKED_MINE, trap::PARTY_SEES);
    let how = Choosing {
        stand: Some(stand),
        run_in,
        object: WALKED_MINE,
        kind: ObjectKind::Trigger,
        choice: crate::target::Choice::Disarm,
        cancel_at: None,
    };
    let middle = floor_at(WALKED_MINE_AT);
    let (mut nearest, mut sprung, mut check) = (f32::MAX, false, None);
    walk_and_choose(&kept, &mut world, &how, |_, last, notices| {
        if let Some(me) = last
            .entities
            .iter()
            .find(|entity| entity.kind == crate::Kind::Avatar(crate::PcSlot(0)))
        {
            nearest = nearest.fmin(crate::math::flat_distance(me.position, middle));
        }
        let told: Vec<(Seat, Notice)> = notices.to_vec();
        sprung |= told
            .iter()
            .any(|(_, n)| *n == Notice::Line(lines::MINE_TRIGGERED));
        check = check.or(checked(&told, lines::DISARM_MINE));
        sprung || check.is_some()
    })?;
    Ok(MineWalk {
        nearest,
        sprung,
        check,
    })
}

/// The walks to disarm a K1 mine from every side and at a run: each stops
/// outside its circle, never setting it off, and disarms it. For the
/// approved test `mine_walk` (awaiting the owner).
pub fn walk_probes() -> Vec<(String, Result<String, String>)> {
    MINE_WALKS
        .iter()
        .map(|&(name, stand, run_in)| {
            let ran = mine_walk(stand, run_in).and_then(
                |MineWalk {
                     nearest,
                     sprung,
                     check,
                 }| {
                    let what = format!("nearest {nearest:.2} m, sprung {sprung}, check {check:?}");
                    let clear = nearest > crate::traps::RADIUS_M;
                    if clear && !sprung && check == Some((None, true)) {
                        Ok(what)
                    } else {
                        Err(what)
                    }
                },
            );
            (format!("mine_walk_{name}"), ran)
        })
        .collect()
}

/// Who fires the probe's bolt at the mine.
#[derive(Clone, Copy, Debug)]
enum Shooter {
    /// The player's own character.
    Player,
    /// The hostile creature (`ALLY`), standing behind the bolt's start.
    Enemy,
    /// A companion in the party that no player controls (`led_world`, with
    /// the lead given back to the player).
    Companion,
}

/// The probe mine as it is before the shot, and the shot itself.
#[derive(Clone, Copy, Debug)]
struct Aim {
    shooter: Shooter,
    /// The mine's trap bits (`snapshot::trap`).
    bits: u8,
    /// The mine has a story script of its own (`probe_sprung`).
    own_script: bool,
    /// The player set the mine.
    laid: bool,
    /// The mine is set on the gate's lock.
    on_lock: bool,
    /// How many bolts fly side by side.
    bolts: usize,
    reason: StepReason,
}

/// A found mine shot once by the player on the authority.
const FOUND: Aim = Aim {
    shooter: Shooter::Player,
    bits: trap::PARTY_SEES,
    own_script: false,
    laid: false,
    on_lock: false,
    bolts: 1,
    reason: StepReason::Authority,
};

/// What a shot at the probe mine did.
#[derive(Debug, Default, PartialEq)]
struct Shot {
    /// The explosions told, each the mine's row at the mine's middle.
    explosions: Vec<(u8, [f32; 3])>,
    /// The mine stands after the shot.
    stands: bool,
    /// The words the scripts told the player.
    said: Vec<String>,
    /// The hit points the hostile creature lost (hundredths), and whether
    /// its newest event names the player as the attacker.
    lost: i32,
    by_player: bool,
    /// The bolts still flying once they are past the mine (`PAST_MINE`).
    flying: usize,
}

/// Where the probe's bolts start (metres): 2.5 m short of the mine, 15 cm
/// over the floor, flying straight over the mine's middle.
const SHOT_FROM: [f32; 2] = [-4.5, -2.0];
const SHOT_LIFT_M: f32 = 0.15;
/// The bolts' speed (units a second): about 51 m/s, 0.41 m a step.
const SHOT_SPEED: f32 = 2000.0;
/// The step by which a bolt that met nothing is 3.25 m on, past the mine
/// and short of the gate's wall.
const PAST_MINE: u64 = 8;

/// The world of `aim`, the mine's row running `probe_shot`.
fn shot_world(aim: Aim) -> Result<crate::world::SimWorld, String> {
    let story = |data: &mut crate::module::ModuleData| {
        if let Some(Placement::Own(mine)) = data.placements.get_mut(MINE as usize)
            && aim.own_script
        {
            mine.scripts
                .push(("OnTrapTriggered".into(), "probe_sprung".into()));
        }
        if let Some(Placement::Own(ally)) = data.placements.get_mut(ALLY as usize) {
            ally.tag = "ally".into();
        }
    };
    if !matches!(aim.shooter, Shooter::Companion) {
        return world_shaped("probe_shot", Sheet::dev_soldier(), 1, 15, story);
    }
    let (mut world, _) = led_world_with(skilled(0, 0), Sheet::dev_soldier(), None)?;
    let mut state = world.script_state().clone();
    state.party.leader = None;
    world.set_script_state(state);
    Ok(world)
}

/// Sets the probe mine up as `aim` says, fires its bolts and steps the world
/// for 20 steps.
fn shoot(aim: Aim) -> Result<Shot, String> {
    use crate::world::{Bolt, Id, NextId};
    let mut world = shot_world(aim)?;
    mark(&mut world, MINE, aim.bits);
    let first = world.snapshot();
    let id_of = |found: &dyn Fn(&crate::Kind) -> bool| {
        first
            .entities
            .iter()
            .find(|entity| found(&entity.kind))
            .map(|entity| entity.id)
            .ok_or_else(|| "a probe body is missing".to_string())
    };
    let player = id_of(&|kind| matches!(kind, crate::Kind::Avatar(_)))?;
    let mine = id_of(&|kind| matches!(kind, crate::Kind::Object(_, MINE)))?;
    let ally = id_of(&|kind| matches!(kind, crate::Kind::Object(_, ALLY)))?;
    let gate = id_of(&|kind| matches!(kind, crate::Kind::Object(_, GATE)))?;
    let owner = match aim.shooter {
        Shooter::Player => player,
        Shooter::Enemy => ally,
        Shooter::Companion => id_of(
            &|kind| matches!(kind, crate::Kind::Object(ObjectKind::Creature, index) if *index > DEEP),
        )?,
    };
    let mut state = world.script_state().clone();
    if aim.laid {
        state.traps.insert(
            mine.0,
            crate::script::TrapState {
                creator: Some(player.0),
                faction: Some(PLAYER),
                ..Default::default()
            },
        );
    }
    if aim.on_lock {
        state.door_mines.insert(
            gate.0,
            crate::script::DoorMine {
                setter: player.0,
                mine: mine.0,
                strength: 0,
                blast_at: u64::MAX,
                open_at: None,
            },
        );
    }
    world.set_script_state(state);
    let hp = |snapshot: &crate::Snapshot| {
        snapshot
            .get(ally)
            .and_then(|entity| entity.fighter)
            .map(|fighter| {
                let by = fighter.newest().next().and_then(|event| event.by);
                (fighter.hp, by == Some(player))
            })
    };
    let (before, _) = hp(&first).ok_or("the creature has no fighter")?;
    let floor = floor_at(SHOT_FROM);
    let base = [floor[0], floor[1], floor[2] + SHOT_LIFT_M].map(|metres| metres / collision::UNIT);
    // Along the ground's own axes, which are turned (`ground_point`).
    let mut way = crate::math::sub(floor_at(MINE_AT), floor);
    crate::math::normalize(&mut way);
    let velocity = crate::math::scale(way, SHOT_SPEED);
    let weapon = Sheet::dev_soldier().main_weapon();
    for _ in 0..aim.bolts {
        let id = {
            let mut next = world.world.resource_mut::<NextId>();
            next.0 += 1;
            next.0 - 1
        };
        world.world.spawn((
            Id(crate::SimId(id)),
            Bolt(crate::combat::missiles::Missile {
                owner,
                weapon,
                cadence_ms: 0,
                share: 1000,
                base,
                from_ms: first.time_ms,
                velocity,
                half_size: 2.0,
                blockable: false,
                until_ms: first.time_ms + crate::combat::weapons::BOLT_LIFE_MS,
                lob: None,
                held: None,
                scripted: false,
                power: false,
            }),
        ));
    }
    let missiles = |snapshot: &crate::Snapshot| {
        (snapshot.entities.iter())
            .filter(|entity| entity.kind == crate::Kind::Missile)
            .count()
    };
    let mut notices = Vec::new();
    let mut last = first.clone();
    let mut flying = 0;
    for step in 1..=20 {
        place(&mut world, AWAY, ALLY_AT);
        let tick = first.tick + step;
        last = crate::step(&mut world, tick, &TickInput::default(), 8, aim.reason);
        notices.extend(world.take_notices());
        if step == PAST_MINE {
            flying = missiles(&last);
        }
    }
    let (after, by_player) = hp(&last).ok_or("the creature is gone")?;
    Ok(Shot {
        explosions: explosions(&notices),
        stands: trap_bits(&last, MINE).is_some(),
        said: notices
            .into_iter()
            .filter_map(|(_, notice)| match notice {
                Notice::Said(words) => Some(words),
                _ => None,
            })
            .collect(),
        lost: before - after,
        by_player,
        flying,
    })
}

/// A player's blaster bolt sets off a mine the party has found
/// (`world::traps::shot`). Each case shoots the probe mine as its `Aim`
/// says and checks what the shot did.
pub(crate) fn shooting() -> Vec<(&'static str, Result<String, String>)> {
    let middle = crate::traps::centre(&mine("mine", MINE_AT, "", &[]).geometry, floor_at(MINE_AT));
    let exploded =
        |shot: &Shot| shot.explosions == [(3, middle)] && !shot.stands && shot.flying == 0;
    // The mine stands, nothing ran, and the bolt flew on through it.
    let stood = |shot: &Shot| {
        shot.explosions.is_empty() && shot.stands && shot.said.is_empty() && shot.flying == 1
    };
    type Case = (
        &'static str,
        Aim,
        fn(&Shot, &dyn Fn(&Shot) -> bool, &dyn Fn(&Shot) -> bool) -> bool,
    );
    let cases: [Case; 10] = [
        ("shot_found_mine_explodes", FOUND, |shot, exploded, _| {
            exploded(shot) && shot.said == ["shot"] && shot.lost == 100 && !shot.by_player
        }),
        (
            "shot_unfound_mine_stands",
            Aim { bits: 0, ..FOUND },
            |shot, _, stood| stood(shot),
        ),
        (
            "shot_story_mine_stands",
            Aim {
                own_script: true,
                ..FOUND
            },
            |shot, _, stood| stood(shot),
        ),
        (
            "shot_by_enemy_stands",
            Aim {
                shooter: Shooter::Enemy,
                ..FOUND
            },
            |shot, _, stood| stood(shot),
        ),
        (
            "shot_by_unplayed_companion_stands",
            Aim {
                shooter: Shooter::Companion,
                ..FOUND
            },
            |shot, _, stood| stood(shot),
        ),
        (
            "shot_laid_mine_is_players_attack",
            Aim {
                laid: true,
                ..FOUND
            },
            |shot, exploded, _| exploded(shot) && shot.lost == 100 && shot.by_player,
        ),
        (
            "shot_disabled_mine_stands",
            Aim {
                bits: trap::PARTY_SEES | trap::DISABLED,
                ..FOUND
            },
            |shot, _, stood| stood(shot),
        ),
        (
            "shot_lock_mine_unchanged",
            Aim {
                on_lock: true,
                ..FOUND
            },
            |shot, _, stood| stood(shot),
        ),
        (
            "shot_in_prediction_tells_nothing",
            Aim {
                reason: StepReason::Predict,
                ..FOUND
            },
            |shot, _, _| shot.explosions.is_empty() && shot.stands && shot.flying == 0,
        ),
        (
            "shot_twice_in_one_step",
            Aim { bolts: 2, ..FOUND },
            |shot, exploded, _| exploded(shot) && shot.said == ["shot"],
        ),
    ];
    let mut out: Vec<_> = cases
        .into_iter()
        .map(|(name, aim, want)| {
            let checked = shoot(aim)
                .and_then(|shot| check(want(&shot, &exploded, &stood), format!("{shot:?}")));
            (name, checked)
        })
        .collect();
    out.push((
        "shot_past_companion_saber_explodes",
        shot_past_companion_saber(&middle),
    ));
    out.push((
        "shot_disruptor_and_lag_compensated_explode",
        shot_disruptor_and_lag(&middle),
    ));
    out.push((
        "shot_mine_dome_edge_and_lent_predict",
        shot_mine_dome_edge_and_lent_predict(&middle),
    ));
    out
}

/// A party companion holding a lit lightsaber directly between the player and
/// a found mine with friendly fire off neither deflects nor claims the bolt:
/// the player's bolt flies cleanly into the mine and detonates it.
fn shot_past_companion_saber(middle: &[f32; 3]) -> Result<String, String> {
    use crate::world::{Bolt, Fighting, Id, NextId, Player};
    let (mut world, companion) = led_world_with(skilled(0, 0), Sheet::dev_jedi(), None)?;
    let mut state = world.script_state().clone();
    state.party.leader = None;
    world.set_script_state(state);
    mark(&mut world, MINE, trap::PARTY_SEES);
    let first = world.snapshot();
    let player = (first.entities.iter())
        .find(|e| matches!(e.kind, crate::Kind::Avatar(_)))
        .map(|e| e.id)
        .ok_or("no player")?;
    // Place the Jedi companion 1 m ahead of the bolt's start on the line to
    // the mine with its lightsaber lit, then step once so `sabers::Blades`
    // populates its bolt boxes.
    let floor = floor_at(SHOT_FROM);
    let mut way = crate::math::sub(floor_at(MINE_AT), floor);
    crate::math::normalize(&mut way);
    let stand = crate::math::mad(floor, 1.0, way);
    {
        let mut bodies = world.world.query::<(&Id, &mut Player, &mut Fighting)>();
        for (id, mut ps, mut f) in bodies.iter_mut(&mut world.world) {
            if id.0 == crate::SimId(companion) {
                ps.0.origin = [
                    stand[0] / collision::UNIT,
                    stand[1] / collision::UNIT,
                    stand[2] / collision::UNIT - crate::motion::SOLE_Z,
                ];
                f.0.saber.on = true;
            }
        }
    }
    let settled = crate::step(
        &mut world,
        first.tick + 1,
        &TickInput::default(),
        8,
        StepReason::Authority,
    );
    let base = [floor[0], floor[1], floor[2] + SHOT_LIFT_M].map(|m| m / collision::UNIT);
    let id = {
        let mut next = world.world.resource_mut::<NextId>();
        next.0 += 1;
        next.0 - 1
    };
    world.world.spawn((
        Id(crate::SimId(id)),
        Bolt(crate::combat::missiles::Missile {
            owner: player,
            weapon: Sheet::dev_soldier().main_weapon(),
            cadence_ms: 0,
            share: 1000,
            base,
            from_ms: settled.time_ms,
            velocity: crate::math::scale(way, SHOT_SPEED),
            half_size: 2.0,
            blockable: true,
            until_ms: settled.time_ms + crate::combat::weapons::BOLT_LIFE_MS,
            lob: None,
            held: None,
            scripted: false,
            power: false,
        }),
    ));
    let mut notices = Vec::new();
    let mut hijacked = false;
    for step in 2..=20 {
        let snap = crate::step(
            &mut world,
            first.tick + step,
            &TickInput::default(),
            8,
            StepReason::Authority,
        );
        hijacked |= (snap.entities.iter())
            .filter_map(|e| e.missile)
            .any(|m| m.owner == crate::SimId(companion));
        notices.extend(world.take_notices());
    }
    let after = world.snapshot();
    let gone = trap_bits(&after, MINE).is_none();
    let boom = explosions(&notices);
    check(
        !hijacked && gone && boom.len() == 1 && boom[0].1 == *middle,
        format!("hijacked by companion blade {hijacked}, mine gone {gone}, explosions {boom:?}"),
    )
}

/// Firing at a found mine through `firing::fire` sets it off both with a
/// hitscan Disruptor and with a lag-compensated blaster shot (`lag_ms > 0`) at
/// close range without leaving a second bolt in flight.
fn shot_disruptor_and_lag(middle: &[f32; 3]) -> Result<String, String> {
    use crate::combat::mind;
    use crate::combat::sheet::{Blaster, Delivery, Weapon};
    use crate::input::{Seat, buttons, holds};
    use crate::world::{Fighting, Id, Player};

    let fire_with = |blaster: Blaster, lag_ms: u16| -> Result<(usize, bool, usize), String> {
        let mut sheet = Sheet::dev_soldier();
        sheet.weapons[0] = Some(Weapon {
            delivery: Delivery::Blaster(blaster),
            ..sheet.main_weapon()
        });
        let mut world = world_shaped("probe_shot", sheet, 1, 15, |_| {})?;
        mark(&mut world, MINE, trap::PARTY_SEES);
        let stand = floor_at([-3.6, -2.0]);
        let target = floor_at(MINE_AT);
        let target_u = [target[0], target[1], target[2] + 0.1].map(|m| m / collision::UNIT);
        let player = (world.snapshot().entities.iter())
            .find(|e| matches!(e.kind, crate::Kind::Avatar(_)))
            .map(|e| e.id)
            .ok_or("no player")?;
        let mut aimed = crate::input::Command::default();
        {
            let mut bodies = world.world.query::<(&Id, &mut Player, &mut Fighting)>();
            for (id, mut ps, mut f) in bodies.iter_mut(&mut world.world) {
                if id.0 == player {
                    ps.0.origin = [
                        stand[0] / collision::UNIT,
                        stand[1] / collision::UNIT,
                        stand[2] / collision::UNIT - crate::motion::SOLE_Z,
                    ];
                    let (pitch, yaw) = mind::aim(mind::crosshair(&ps.0), target_u);
                    aimed = mind::looking(&ps.0, pitch, yaw);
                    aimed.holds = holds::AIM;
                    f.0.sheath = crate::combat::Sheath::Drawn;
                }
            }
        }
        // Build history ticks while steadying aim so `view_lag` rewinds cleanly
        // and hip-fire bloom is settled to zero.
        for _ in 0..40 {
            let mut input = TickInput::default();
            input.insert(Seat(0), aimed);
            let tick = world.tick() + 1;
            crate::step(&mut world, tick, &input, 8, StepReason::Authority);
            let _ = world.take_notices();
        }
        let mut fire_input = TickInput::default();
        fire_input.set_view_lag(Seat(0), lag_ms);
        let mut shot_cmd = aimed;
        shot_cmd.buttons = buttons::ATTACK;
        fire_input.insert(Seat(0), shot_cmd);
        let mut notices = Vec::new();
        let tick = world.tick() + 1;
        let first_after = crate::step(&mut world, tick, &fire_input, 8, StepReason::Authority);
        let lingering = (first_after.entities.iter())
            .filter(|e| e.kind == crate::Kind::Missile)
            .count();
        notices.extend(world.take_notices());
        for _ in 0..15 {
            let mut input = TickInput::default();
            input.insert(Seat(0), aimed);
            let tick = world.tick() + 1;
            crate::step(&mut world, tick, &input, 8, StepReason::Authority);
            notices.extend(world.take_notices());
        }
        let boom = explosions(&notices);
        let hit = boom == [(3, *middle)] && trap_bits(&world.snapshot(), MINE).is_none();
        Ok((boom.len(), hit, lingering))
    };

    let disruptor = fire_with(Blaster::Disruptor, 0)?;
    let lagged = fire_with(Blaster::Pistol, 80)?;
    check(
        disruptor.1 && disruptor.2 == 0 && lagged.1 && lagged.2 == 0,
        format!("disruptor {disruptor:?}, 80 ms lag-compensated pistol at 1.6 m {lagged:?}"),
    )
}

/// Aiming at the outer 1.1 m edge of a detected mine's 1.5 m dome detonates it,
/// and a switched (`lent`) companion predicts its shot on `StepReason::Predict`.
fn shot_mine_dome_edge_and_lent_predict(middle: &[f32; 3]) -> Result<String, String> {
    use crate::combat::mind;
    use crate::input::{Seat, buttons, holds};
    use crate::world::{Fighting, Id, Player};

    // 1) Aim 1.1 m to the side of the mine's centre (outside the old 0.75 m box).
    let mut world = world_shaped("probe_shot", Sheet::dev_soldier(), 1, 15, |_| {})?;
    mark(&mut world, MINE, trap::PARTY_SEES);
    let stand = floor_at([-3.6, -2.0]);
    let target = floor_at(MINE_AT);
    let edge_u = [target[0], target[1] + 1.1, target[2] + 0.1].map(|m| m / collision::UNIT);
    let player = (world.snapshot().entities.iter())
        .find(|e| matches!(e.kind, crate::Kind::Avatar(_)))
        .map(|e| e.id)
        .ok_or("no player")?;
    let mut aimed = crate::input::Command::default();
    {
        let mut bodies = world.world.query::<(&Id, &mut Player, &mut Fighting)>();
        for (id, mut ps, mut f) in bodies.iter_mut(&mut world.world) {
            if id.0 == player {
                ps.0.origin = [
                    stand[0] / collision::UNIT,
                    stand[1] / collision::UNIT,
                    stand[2] / collision::UNIT - crate::motion::SOLE_Z,
                ];
                let (pitch, yaw) = mind::aim(mind::crosshair(&ps.0), edge_u);
                aimed = mind::looking(&ps.0, pitch, yaw);
                aimed.holds = holds::AIM;
                f.0.sheath = crate::combat::Sheath::Drawn;
            }
        }
    }
    for _ in 0..40 {
        let mut input = TickInput::default();
        input.insert(Seat(0), aimed);
        let tick = world.tick() + 1;
        crate::step(&mut world, tick, &input, 8, StepReason::Authority);
        let _ = world.take_notices();
    }
    let mut fire = TickInput::default();
    let mut shot_cmd = aimed;
    shot_cmd.buttons = buttons::ATTACK;
    fire.insert(Seat(0), shot_cmd);
    let tick = world.tick() + 1;
    crate::step(&mut world, tick, &fire, 8, StepReason::Authority);
    let mut notices = world.take_notices();
    for _ in 0..15 {
        let mut input = TickInput::default();
        input.insert(Seat(0), aimed);
        let tick = world.tick() + 1;
        crate::step(&mut world, tick, &input, 8, StepReason::Authority);
        notices.extend(world.take_notices());
    }
    let boom = explosions(&notices);
    let edge_hit = boom == [(3, *middle)] && trap_bits(&world.snapshot(), MINE).is_none();

    // 2) Switched (`lent`) companion predicts its shot on `StepReason::Predict`.
    let (mut lent_world, companion) =
        led_world_with(Sheet::dev_soldier(), Sheet::dev_soldier(), None)?;
    let companion_id = (lent_world.snapshot().entities.iter())
        .find(|e| e.kind == crate::Kind::Object(ObjectKind::Creature, companion))
        .map(|e| e.id)
        .ok_or("no companion entity")?;
    {
        let mut bodies = lent_world.world.query::<(&Id, &mut Fighting)>();
        for (id, mut f) in bodies.iter_mut(&mut lent_world.world) {
            if id.0 == companion_id {
                f.0.sheath = crate::combat::Sheath::Drawn;
            }
        }
    }
    let mut predict_input = TickInput::default();
    predict_input.insert(
        Seat(0),
        crate::input::Command {
            buttons: buttons::ATTACK,
            ..crate::input::Command::default()
        },
    );
    let next_tick = lent_world.tick() + 1;
    let predicted = crate::step(
        &mut lent_world,
        next_tick,
        &predict_input,
        8,
        StepReason::Predict,
    );
    let lent_predicted = predicted
        .entities
        .iter()
        .filter_map(|e| e.missile)
        .any(|m| m.owner == companion_id);
    check(
        edge_hit && lent_predicted,
        format!("edge_hit {edge_hit} ({boom:?}), lent_predicted {lent_predicted}"),
    )
}
