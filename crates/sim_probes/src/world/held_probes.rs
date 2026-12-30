//! The probes of a creature held at 1 hit point by its Min1HP flag (`kjk
//! sim probes "min1hp damaged"`), on the proving ground, no install. A
//! creature with Min1HP and a damaged script is hit twice by a script's
//! damage, each blow far more than its hit points:
//! - the first blow takes it to 1 hit point, and its damaged script runs
//!   and sees 1;
//! - the second blow takes nothing, as the floor holds it at 1, but its
//!   damaged script runs again. TSLRCM's Visas Marr waits for that run to
//!   yield (`k_visas_damage`, #571).

use super::{Hit, Hits, Id, Object, SimWorld};
use crate::StepReason;
use crate::combat::damage::Source;
use crate::combat::sheet::{Sheet, flags};
use crate::input::{Seat, TickInput};
use crate::module::{ObjectData, ObjectKind, Placement};
use crate::probe::{Checks, check};
use crate::script::Pending;
use crate::script::dialogue::Conversation;
use crate::snapshot::Snapshot;
use fmt_odyssey::ncs::{Const, Ncs, Op};
use script_ncs::probes::Asm;
use script_ncs::vm::ObjectId;

const MSEC: u32 = 8;
const TARGET: &str = "probe_held";
/// The custom token the damaged script writes the creature's hit points to.
const SEEN: i32 = 90;
/// What the clearing script writes to it.
const CLEARED: &str = "none";
/// The steps waited after each blow: one second, past the damaged
/// script's wait (`scripts::DAMAGED_EVERY_MS`).
const WAIT_STEPS: usize = 1000 / MSEC as usize;

/// The routines the probe's scripts call, each after its number.
const CATALOG: &str = r#"
// 0
void SetCustomToken(int nCustomTokenNumber, string sTokenValue);
// 1
string IntToString(int nInteger);
// 2
int GetCurrentHitPoints(object oObject = OBJECT_SELF);
// 3
object GetObjectByTag(string sTag, int nNth = 0);
// 4
void ApplyEffectToObject(int nDurationType, effect eEffect, object oTarget, float fDuration = 0.0f);
// 5
effect EffectDamage(int nDamageAmount, int nDamageType = DAMAGE_TYPE_UNIVERSAL, int nDamagePower = DAMAGE_POWER_NORMAL);
int DAMAGE_TYPE_UNIVERSAL = 8;
int DAMAGE_POWER_NORMAL = 0;
"#;

fn call(routine: u16, args: u8) -> Op {
    Op::Action { routine, args }
}

fn int(value: i32) -> Op {
    Op::Const(Const::Int(value))
}

fn text(value: &str) -> Op {
    Op::Const(Const::String(value.as_bytes().to_vec()))
}

/// The damaged script: token `SEEN` set to the creature's hit points.
fn damaged() -> Ncs {
    let mut asm = Asm::default();
    asm.op(Op::Const(Const::Object(0)))
        .op(call(2, 1))
        .op(call(1, 1))
        .op(int(SEEN))
        .op(call(0, 2))
        .op(Op::Retn);
    asm.build()
}

/// Token `SEEN` set to `CLEARED`.
fn clear() -> Ncs {
    let mut asm = Asm::default();
    asm.op(text(CLEARED))
        .op(int(SEEN))
        .op(call(0, 2))
        .op(Op::Retn);
    asm.build()
}

/// 1000 points of universal damage on the creature, at once.
fn blow() -> Ncs {
    let mut asm = Asm::default();
    asm.op(Op::Const(Const::Float(0.0)))
        .op(int(0))
        .op(text(TARGET))
        .op(call(3, 2))
        .op(int(0))
        .op(int(8))
        .op(int(1000))
        .op(call(5, 3))
        .op(int(0))
        .op(call(4, 4))
        .op(Op::Retn);
    asm.build()
}

fn step(world: &mut SimWorld) -> Snapshot {
    let mut input = TickInput::default();
    input.insert(Seat(0), crate::input::Command::default());
    let tick = world.tick() + 1;
    crate::step(world, tick, &input, MSEC, StepReason::Authority)
}

/// The module runs `script`, then the world plays `steps` steps; what
/// token `SEEN` reads after.
fn run(world: &mut SimWorld, script: &str, steps: usize) -> String {
    let mut state = world.script_state().clone();
    state
        .pending
        .push_back(Pending::new(script, crate::script::MODULE));
    world.set_script_state(state);
    let mut last = step(world);
    for _ in 1..steps {
        last = step(world);
    }
    super::power_cycle_probes::token(&last, SEEN)
}

/// A proving-ground world with a `Min1HP` creature whose `OnDamaged` script
/// writes its current hit points to custom token `SEEN`.
fn ground_world() -> Result<SimWorld, String> {
    let ground = crate::determinism::proving_ground();
    let mut data = (**ground.module().ok_or("the ground has no module")?).clone();
    let entry = data.entry.position;
    let sheet = Sheet {
        flags: flags::MIN_ONE_HP,
        ..Sheet::dev_soldier()
    };
    data.placements.push(Placement::Own(ObjectData {
        sheet: Some(sheet),
        template: TARGET.to_string(),
        scripts: vec![("ScriptDamaged".into(), "probe_held_damaged".into())],
        ..ObjectData::bare(
            ObjectKind::Creature,
            TARGET,
            [entry[0] + 2.0, entry[1] + 3.0, entry[2]],
        )
    }));
    let library = crate::probe::library(
        CATALOG,
        [
            ("probe_held_damaged", damaged()),
            ("probe_held_clear", clear()),
            ("probe_held_blow", blow()),
        ],
    );
    let mut world = SimWorld::new(
        crate::WorldConfig::one_seat(),
        ground.with_module(data).with_scripts(library),
    )
    .map_err(|error| error.to_string())?;
    step(&mut world);
    Ok(world)
}

/// Starts or ends a paused party conversation holding the world.
fn set_held(world: &mut SimWorld, held: bool) -> Snapshot {
    let mut state = world.script_state().clone();
    state.talk.conversations.clear();
    if held {
        state.talk.conversations.push(Conversation {
            id: 1,
            dialog: "probe_held".into(),
            owner: ObjectId(1),
            pc: ObjectId(1),
            asker: ObjectId(1),
            partner: ObjectId::INVALID,
            entry: 0,
            speaker: ObjectId(1),
            replies: Vec::new(),
            shown_ms: 0,
            until_ms: u64::MAX,
            auto: false,
            paused: true,
            marks: Default::default(),
            camera: 0,
            listener: ObjectId(1),
            joined: Vec::new(),
            party: true,
            locked: true,
            asking: ObjectId::INVALID,
            ..crate::script::dialogue_probes::conversation()
        });
    }
    world.set_script_state(state);
    if !held {
        world
            .world
            .resource_mut::<super::Talking>()
            .0
            .conversations
            .clear();
    }
    step(world)
}

/// What token `SEEN` read after the first blow, after the clearing, and
/// after the second blow.
fn blows() -> Result<[String; 3], String> {
    let mut world = ground_world()?;
    Ok([
        run(&mut world, "probe_held_blow", WAIT_STEPS),
        run(&mut world, "probe_held_clear", 1),
        run(&mut world, "probe_held_blow", WAIT_STEPS),
    ])
}

/// Staged cutscene damage (`EffectDamage`) during a world-holding scene fires
/// `Hook::Damaged` immediately (and preserves the staged flag across
/// `DAMAGED_EVERY_MS` for a rapid second blow), whereas unstaged live-combat
/// damage stays owed until the held scene ends.
fn during_held_scene() -> Result<(bool, String, String, bool, String, String), String> {
    let mut staged_world = ground_world()?;
    let snap = set_held(&mut staged_world, true);
    let staged_held = snap.holds_world();
    let _ = run(&mut staged_world, "probe_held_clear", 1);
    let staged_first = run(&mut staged_world, "probe_held_blow", 2);
    let _ = run(&mut staged_world, "probe_held_clear", 1);
    let staged_second = run(&mut staged_world, "probe_held_blow", WAIT_STEPS + 4);

    let mut live_world = ground_world()?;
    let snap = set_held(&mut live_world, true);
    let live_held = snap.holds_world();
    let target = {
        let mut q = live_world.world.query::<(&Id, &Object)>();
        q.iter(&live_world.world)
            .find(|(_, object)| object.facts.as_ref().is_some_and(|f| f.tag == TARGET))
            .map(|(id, _)| id.0)
            .ok_or("probe_held target missing from world")?
    };
    let _ = run(&mut live_world, "probe_held_clear", 1);
    live_world.world.resource_mut::<Hits>().0.push(Hit {
        attacker: crate::SimId(u32::MAX),
        target,
        source: Source::Script {
            damage: 1000,
            damage_type: None,
            cast: false,
            shot: None,
            staged: false,
        },
        point: None,
        direction: None,
    });
    let mut last = step(&mut live_world);
    for _ in 1..WAIT_STEPS {
        last = step(&mut live_world);
    }
    let while_held = super::power_cycle_probes::token(&last, SEEN);
    let _ = set_held(&mut live_world, false);
    let mut after_release = step(&mut live_world);
    for _ in 0..8 {
        after_release = step(&mut live_world);
    }
    let after_held = super::power_cycle_probes::token(&after_release, SEEN);
    Ok((
        staged_held,
        staged_first,
        staged_second,
        live_held,
        while_held,
        after_held,
    ))
}

/// Live-combat damage held back during a world-holding scene stays owed even
/// when a staged cutscene hit arrives during the same scene: the staged hit
/// fires `Hook::Damaged` immediately for its own damage, and the held-back
/// live-combat damage still fires once the held scene releases.
fn mixed_live_and_staged() -> Result<(String, String), String> {
    let mut world = ground_world()?;
    let _ = set_held(&mut world, true);
    let target = {
        let mut q = world.world.query::<(&Id, &Object)>();
        q.iter(&world.world)
            .find(|(_, object)| object.facts.as_ref().is_some_and(|f| f.tag == TARGET))
            .map(|(id, _)| id.0)
            .ok_or("probe_held target missing from world")?
    };
    let _ = run(&mut world, "probe_held_clear", 1);
    // Live-combat hit while world is held: stays owed.
    world.world.resource_mut::<Hits>().0.push(Hit {
        attacker: crate::SimId(u32::MAX),
        target,
        source: Source::Script {
            damage: 5,
            damage_type: None,
            cast: false,
            shot: None,
            staged: false,
        },
        point: None,
        direction: None,
    });
    for _ in 0..4 {
        step(&mut world);
    }
    // Staged hit while world is still held: fires immediately for staged part.
    world.world.resource_mut::<Hits>().0.push(Hit {
        attacker: crate::SimId(u32::MAX),
        target,
        source: Source::Script {
            damage: 2,
            damage_type: None,
            cast: false,
            shot: None,
            staged: true,
        },
        point: None,
        direction: None,
    });
    let mut mid = step(&mut world);
    for _ in 1..4 {
        mid = step(&mut world);
    }
    let during_held = super::power_cycle_probes::token(&mid, SEEN);
    // Clear token and wait past DAMAGED_EVERY_MS while releasing the held scene.
    let _ = run(&mut world, "probe_held_clear", WAIT_STEPS);
    let _ = set_held(&mut world, false);
    let mut after = step(&mut world);
    for _ in 0..8 {
        after = step(&mut world);
    }
    let after_release = super::power_cycle_probes::token(&after, SEEN);
    Ok((during_held, after_release))
}

pub fn probes() -> Checks {
    let seen = match blows() {
        Ok(seen) => seen,
        Err(error) => return vec![("min1hp_damaged_at_one", Err(error))],
    };
    let [first, cleared, second] = &seen;
    let mut out = vec![
        (
            "min1hp_held_at_one",
            check(
                first == "1" && cleared == CLEARED,
                format!("the damaged script saw {first} after the first blow, then {cleared}"),
            ),
        ),
        (
            "min1hp_damaged_at_one",
            check(
                second == "1",
                format!(
                    "after a second blow at 1 hit point, the damaged script's token reads {second} \
                     (\"{CLEARED}\" if the script did not run)"
                ),
            ),
        ),
    ];
    match during_held_scene() {
        Ok((staged_held, staged_first, staged_second, live_held, while_held, after_held)) => {
            out.push((
                "staged_damage_during_held_scene",
                check(
                    staged_held && staged_first == "1" && staged_second == "1",
                    format!(
                        "held={staged_held}, first staged blow token={staged_first}, \
                         second staged blow across cooldown token={staged_second}"
                    ),
                ),
            ));
            out.push((
                "live_damage_deferred_during_held_scene",
                check(
                    live_held && while_held == CLEARED && after_held == "1",
                    format!(
                        "held={live_held}, while held token={while_held}, \
                         after release token={after_held}"
                    ),
                ),
            ));
        }
        Err(error) => out.push(("staged_damage_during_held_scene", Err(error))),
    }
    match mixed_live_and_staged() {
        Ok((during_held, after_release)) => {
            out.push((
                "mixed_live_and_staged_damage_during_held_scene",
                check(
                    during_held != CLEARED && after_release != CLEARED,
                    format!("during held token={during_held}, after release token={after_release}"),
                ),
            ));
        }
        Err(error) => out.push(("mixed_live_and_staged_damage_during_held_scene", Err(error))),
    }
    out
}

/// P3 probe: a non-party NPC executing a scripted `Action::Attack` whose
/// `Source::Weapon` hit lands while a world-holding cutscene plays (`view.held`)
/// fires `Hook::Damaged` immediately (105per Coorta hololog), while unscripted
/// weapon damage remains deferred until release.
pub fn scripted_attack_damaged_during_held_probes() -> Checks {
    let ground = crate::determinism::proving_ground();
    let mut data = match ground.module() {
        Some(m) => (**m).clone(),
        None => {
            return vec![(
                "scripted_attack_damaged_during_held",
                Err("no module".into()),
            )];
        }
    };
    data.repute = crate::module::Repute::at_war([
        crate::combat::sheet::factions::PLAYER,
        crate::combat::sheet::factions::HOSTILE_1,
    ]);
    let entry = data.entry.position;
    data.placements.push(Placement::Own(ObjectData {
        sheet: Some(Sheet {
            flags: flags::MIN_ONE_HP,
            ..Sheet::dev_soldier()
        }),
        template: TARGET.to_string(),
        scripts: vec![("ScriptDamaged".into(), "probe_held_damaged".into())],
        ..ObjectData::bare(
            ObjectKind::Creature,
            TARGET,
            [entry[0] + 2.0, entry[1] + 3.0, entry[2]],
        )
    }));
    data.placements.push(Placement::Own(ObjectData {
        sheet: Some(Sheet {
            faction: crate::combat::sheet::factions::HOSTILE_1,
            ..Sheet::dev_soldier()
        }),
        template: "holo_shooter".to_string(),
        ..ObjectData::bare(
            ObjectKind::Creature,
            "holo_shooter",
            [entry[0] - 2.0, entry[1] + 3.0, entry[2]],
        )
    }));
    let library = crate::probe::library(
        CATALOG,
        [
            ("probe_held_damaged", damaged()),
            ("probe_held_clear", clear()),
        ],
    );
    let mut world = match SimWorld::new(
        crate::WorldConfig::one_seat(),
        ground.with_module(data).with_scripts(library),
    ) {
        Ok(world) => world,
        Err(error) => {
            return vec![(
                "scripted_attack_damaged_during_held",
                Err(error.to_string()),
            )];
        }
    };
    step(&mut world);
    let (target, shooter) = {
        let mut q = world.world.query::<(&Id, &Object)>();
        let mut t = None;
        let mut s = None;
        for (id, object) in q.iter(&world.world) {
            match object.facts.as_ref().map(|f| f.tag.as_str()) {
                Some(TARGET) => t = Some(id.0),
                Some("holo_shooter") => s = Some(id.0),
                _ => {}
            }
        }
        match (t, s) {
            (Some(t), Some(s)) => (t, s),
            _ => {
                return vec![(
                    "scripted_attack_damaged_during_held",
                    Err("missing target or shooter".into()),
                )];
            }
        }
    };

    let weapon = crate::combat::Weapon::plain(
        12,
        10,
        10,
        (10, 10),
        crate::combat::sheet::damage_types::ENERGY,
        [crate::combat::sheet::feats::PROFICIENCY_BLASTER; 3],
    );

    let _ = set_held(&mut world, true);
    let _ = run(&mut world, "probe_held_clear", 1);

    // 1. Unscripted weapon hit while held stays deferred.
    world.world.resource_mut::<Hits>().0.push(Hit {
        attacker: shooter,
        target,
        source: Source::Weapon {
            weapon,
            cadence_ms: 1500,
            share: 1000,
            area: false,
            second: None,
            sure: true,
        },
        point: None,
        direction: None,
    });
    let mut snap = step(&mut world);
    for _ in 0..4 {
        snap = step(&mut world);
    }
    let unscripted_held = super::power_cycle_probes::token(&snap, SEEN);

    // 2. Clear held state, mark shooter's scripted Action::Attack against `target`, wait past cooldown.
    let _ = set_held(&mut world, false);
    let _ = run(&mut world, "probe_held_clear", WAIT_STEPS);
    let _ = set_held(&mut world, true);
    // 2a. An unscripted `Intent` alone (e.g. generic combat AI without an active
    // scripted `Action::Attack`) does not fire staged `OnDamaged` during held scenes.
    let mut state = world.script_state().clone();
    state.intents.insert(
        shooter.0,
        crate::script::actions::Intent {
            target: ObjectId(target.0),
            passive: false,
            talent: None,
        },
    );
    world.set_script_state(state);
    world.world.resource_mut::<Hits>().0.push(Hit {
        attacker: shooter,
        target,
        source: Source::Weapon {
            weapon,
            cadence_ms: 1500,
            share: 1000,
            area: false,
            second: None,
            sure: true,
        },
        point: None,
        direction: None,
    });
    for _ in 0..4 {
        snap = step(&mut world);
    }
    let intent_only_held = super::power_cycle_probes::token(&snap, SEEN);

    // 2b. Queueing an explicit scripted `Action::Attack` fires staged `OnDamaged`
    // immediately while the world is held (`105per` Coorta hololog).
    let mut state = world.script_state().clone();
    state.actions.insert(
        shooter.0,
        vec![crate::script::actions::Queued {
            action: crate::script::actions::Action::Attack {
                target: ObjectId(target.0),
                passive: false,
            },
            started_ms: Some(snap.time_ms),
        }],
    );
    world.set_script_state(state);
    world.world.resource_mut::<Hits>().0.push(Hit {
        attacker: shooter,
        target,
        source: Source::Weapon {
            weapon,
            cadence_ms: 1500,
            share: 1000,
            area: false,
            second: None,
            sure: true,
        },
        point: None,
        direction: None,
    });
    for _ in 0..4 {
        snap = step(&mut world);
    }
    let scripted_during_held = super::power_cycle_probes::token(&snap, SEEN);

    vec![(
        "scripted_attack_damaged_during_held",
        check(
            unscripted_held == CLEARED
                && intent_only_held == CLEARED
                && scripted_during_held == "1",
            format!(
                "unscripted={unscripted_held}, intent_only={intent_only_held}, scripted={scripted_during_held}"
            ),
        ),
    )]
}
