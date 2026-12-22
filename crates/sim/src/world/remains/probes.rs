//! The probes of `remains` (`kjk sim probes`).

use super::super::scripts::Scripts;
use super::super::{Fighting, Id, Object, SimWorld};
use super::*;
use crate::action::Action;
use crate::input::Seat;
use crate::math::DetFloat as _;
use crate::module::{Body, Placement};
use crate::probe::check;
use crate::snapshot::{EntityState, Kind, Snapshot, Spawned};
use crate::{StepReason, TickInput};

/// The remains' checks, on the proving ground with two creatures added
/// beside the entry and both killed: one wearing a rifle and carrying a
/// medpac (both droppable), a hide that does not drop and 25 gold, its
/// appearance taking it away 2 s after its death, fading over 0.6 s; one
/// whose death script keeps it (`SetIsDestroyable(FALSE)`). The first's
/// body leaves the world at its delay, gone to scripts then (its fade is
/// the client's), a script's `DestroyObject` by its tag after finding
/// nothing, its remains standing where it lay once the fade is over: a
/// placeable with no tag, named and drawn as its bag's row, holding the
/// rifle, the medpac and the gold; the kept one stays, a `DestroyObject` on
/// it refused, and leaves nothing. One whose bag's row is a corpse is never
/// taken away (`corpse_lies_on`). A
/// save made then holds the remains and what they hold; the world loaded
/// from it opens them, takes all, closes them, and they go. The player
/// running through where the first lies leaves its body where it fell
/// (`walked_through`). Run twice, the two end in the same state. For the
/// approved test `corpse_remains`.
pub fn probes() -> Vec<(&'static str, Result<String, String>)> {
    let ran = match scenario() {
        Ok(ran) => ran,
        Err(why) => return vec![("remains_scenario", Err(why))],
    };
    let again = scenario().map(|again| again.last.hash());
    let (taken, faded) = (ran.killed_ms + 2000, ran.killed_ms + 2600);
    let body_until = ran
        .steps
        .iter()
        .rfind(|step| step.body.is_some())
        .map(|step| step.ms);
    let bag_from = ran.steps.iter().find(|step| step.bag).map(|step| step.ms);
    let near = |ms: Option<u64>, due: u64| {
        ms.is_some_and(|ms| ms + 2 * u64::from(MSEC) >= due && ms <= due)
    };
    let made = ran.made.as_ref();
    let took = |snapshot: &Snapshot| {
        let mut carried: Vec<String> = snapshot
            .goods
            .carried(crate::inventory::PARTY)
            .map(|(_, item)| item.template.clone())
            .collect();
        carried.sort();
        (carried, snapshot.goods.gold)
    };
    let bag_left = ran.last.entities.iter().any(|entity| {
        made.is_some_and(|(index, ..)| entity.kind == Kind::Object(ObjectKind::Placeable, *index))
    });
    vec![
        (
            "taken_after_delay_remains_after_fade",
            check(
                near(body_until, taken) && near(bag_from, faded),
                format!(
                    "killed at {} ms: the body in the world until {body_until:?}, the remains \
                     from {bag_from:?}",
                    ran.killed_ms
                ),
            ),
        ),
        (
            "remains_hold_what_drops",
            check(
                made.is_some_and(|(_, spawned, _)| {
                    spawned.template == bag_template(2)
                        && spawned.holds
                            == [
                                ("rifle".to_string(), 1),
                                ("medpac".to_string(), 1),
                                (CREDITS.to_string(), 25),
                            ]
                }),
                format!("{:?}", made.map(|(_, spawned, _)| spawned)),
            ),
        ),
        (
            "remains_a_placeable",
            check(
                made.is_some_and(|(_, _, (facts, at))| {
                    facts.kind == ObjectKind::Placeable
                        && facts.tag.is_empty()
                        && facts.name == NAME
                        && facts.container
                        && facts.inventory.len() == 3
                        && (at[0] - ran.lies[0]).abs() < 0.01
                        && (at[1] - ran.lies[1]).abs() < 0.01
                }),
                format!(
                    "{:?} at {:?}, the body at {:?}",
                    made.map(|(_, _, (facts, _))| (&facts.name, &facts.tag, facts.kind)),
                    made.map(|(_, _, (_, at))| at),
                    ran.lies
                ),
            ),
        ),
        (
            "remains_targeted_where_they_lie",
            check(
                ran.targeted.is_some_and(|at| {
                    (at[0] - ran.lies[0]).abs() < 0.01 && (at[1] - ran.lies[1]).abs() < 0.01
                }),
                format!(
                    "the target block finds them at {:?}, the body at {:?}",
                    ran.targeted, ran.lies
                ),
            ),
        ),
        (
            "kept_stays",
            check(
                ran.kept && ran.bags == 1,
                format!(
                    "the kept body there {}, remains made {}",
                    ran.kept, ran.bags
                ),
            ),
        ),
        ("corpse_lies_on", corpse_lies_on()),
        (
            "save_keeps_remains",
            check(ran.saved.is_ok(), format!("{:?}", ran.saved)),
        ),
        (
            "taken_all_and_gone",
            check(
                took(&ran.last) == (vec!["medpac".to_string(), "rifle".to_string()], 25)
                    && !bag_left,
                format!(
                    "the party {:?}, the remains left {bag_left}",
                    took(&ran.last)
                ),
            ),
        ),
        (
            "body_not_shoved",
            match walked_through() {
                Ok((passed, drift)) => check(
                    passed && drift < 0.01,
                    format!(
                        "the player walked past the body {passed}, the body moved {drift:.3} m \
                         while it lay"
                    ),
                ),
                Err(why) => Err(why),
            },
        ),
        (
            "same_every_run",
            check(
                again.as_ref().is_ok_and(|hash| *hash == ran.last.hash()),
                format!("{} then {again:?}", ran.last.hash().short()),
            ),
        ),
        (
            "remains_survive_leaving_during_fade",
            survive_leaving_during_fade(),
        ),
    ]
}

/// Leaving a module after `DESTROY_MS` removed a creature's id from `ids`,
/// while its remains bag is still waiting out `FADE_MS` in `state.corpses`,
/// stashes the corpse with the left module instead of spawning its bag in
/// the next module, and restores it when returning.
fn survive_leaving_during_fade() -> Result<String, String> {
    use crate::script::State;
    use std::collections::BTreeSet;

    let mut state = State::default();
    let bag = Bag {
        row: 0,
        at: [1.0, 2.0, 0.0],
        yaw: 45.0,
    };
    state.corpses.insert(
        42,
        Corpse {
            due_ms: 5000,
            bag: Some(bag),
            died_ms: 1000,
            waits: Vec::new(),
        },
    );
    state.leave_module("tar_m02ad", &BTreeSet::from([1, 2]), 4500);
    let cleared = state.corpses.is_empty();
    state.return_to("tar_m02ad", 14500);
    let restored = state
        .corpses
        .get(&42)
        .is_some_and(|c| c.bag == Some(bag) && c.due_ms == 15000 && c.died_ms == 11000);
    check(
        cleared && restored,
        format!("cleared while away {cleared}, restored on return {restored}"),
    )
}

/// The name the probe's bag rows have.
const NAME: &str = "Remains";
/// The steps' length (ms), and the step the two die in.
const MSEC: u32 = 8;
const KILL_STEP: u64 = 4;
/// The step a script destroys the fallen one, its body fading (2.3 s
/// after its death: out of the world at 2 s, faded at 2.6 s).
const DESTROY_AGAIN_STEP: u64 = KILL_STEP + 2300 / MSEC as u64;
/// How many steps the scenario runs before saving.
const STEPS: u64 = 400;
/// How long the player runs through the fallen one (steps: 0.8 s), and
/// the step before its body is taken away (2 s after its death).
const WALK_STEPS: u64 = 100;
const TAKEN_STEP: u64 = KILL_STEP + 1900 / MSEC as u64;

/// A step as the scenario saw it: its time, the fallen body (`None` gone,
/// else whether it is fading out: a lifetime set), whether the remains
/// stand.
struct Step {
    ms: u64,
    body: Option<bool>,
    bag: bool,
}

/// What a run saw: when the two died (sim ms), where the fallen one lay
/// (metres), each step; the remains as made (their number, what snapshots
/// carry, their facts and place); whether the kept body stayed and how
/// many remains were made; the save made then, back the same and loaded;
/// the loaded world's last snapshot, the remains taken from and closed.
struct Ran {
    killed_ms: u64,
    lies: [f32; 3],
    steps: Vec<Step>,
    made: Option<(u32, Spawned, (ObjectData, [f32; 3]))>,
    /// Where the target block finds the remains (`target::candidates`).
    targeted: Option<[f32; 3]>,
    kept: bool,
    bags: usize,
    saved: Result<(), String>,
    last: Snapshot,
}

fn creature(snapshot: &Snapshot, index: u32) -> Option<&EntityState> {
    snapshot
        .entities
        .iter()
        .find(|entity| entity.kind == Kind::Object(ObjectKind::Creature, index))
}

/// The death script that keeps its creature: `SetIsDestroyable(FALSE)`;
/// and one destroying the fallen one and the kept one
/// (`DestroyObject(GetObjectByTag(..))`), run as the fallen one's body
/// fades: the kept one is not destroyed (TSL's `CSWSCreature::EventHandler`
/// passes `EVENT_DESTROY_OBJECT` over for a creature not destroyable, so
/// 506OND's `a_end_game` destroys Tobin's body and finds him still there to
/// raise for Kreia's scene) [verify in K1's exe].
fn keeping_script() -> crate::script::Library {
    use fmt_odyssey::ncs::{Const, Op};
    const CATALOG: &str = r#"
// 0
void SetIsDestroyable(int bDestroyable, int bRaiseable = TRUE, int bSelectableWhenDead = FALSE);
// 1
void DestroyObject(object oDestroy, float fDelay=0.0f, int bNoFade = FALSE, float fDelayUntilFade = 0.0f);
// 2
object GetObjectByTag(string sTag, int nNth=0);
// 3
int GetIsObjectValid(object oObject);
// 4
void SetGlobalNumber(string sIdentifier, int nValue);
// 5
void DelayCommand(float fSeconds, action aActionToDelay);
"#;
    let mut keep = script_ncs::probes::Asm::default();
    for value in [0, 1, 0] {
        keep.op(Op::Const(Const::Int(value)));
    }
    keep.op(Op::Action {
        routine: 0,
        args: 3,
    })
    .op(Op::Retn);
    let mut destroy = script_ncs::probes::Asm::default();
    for tag in [&b"fallen"[..], b"kept"] {
        destroy
            .op(Op::Const(Const::Int(0)))
            .op(Op::Const(Const::String(tag.to_vec())))
            .op(Op::Action {
                routine: 2,
                args: 2,
            })
            .op(Op::Action {
                routine: 1,
                args: 1,
            });
    }
    destroy.op(Op::Retn);
    // `SetGlobalNumber(global, GetIsObjectValid(GetObjectByTag("fallen", 0)))`.
    let look = |global: &str| {
        let mut look = script_ncs::probes::Asm::default();
        look.op(Op::Const(Const::Int(0)))
            .op(Op::Const(Const::String(b"fallen".to_vec())))
            .op(Op::Action {
                routine: 2,
                args: 2,
            })
            .op(Op::Action {
                routine: 3,
                args: 1,
            })
            .op(Op::Const(Const::String(global.as_bytes().to_vec())))
            .op(Op::Action {
                routine: 4,
                args: 2,
            })
            .op(Op::Retn);
        look.build()
    };
    let looks = LOOKS.map(|(script, global)| (script, look(global)));
    // `DelayCommand(delay, SetGlobalNumber(REACTED, 1))`: a death script
    // deferring code to the moment its body goes (TSL's `a_gbl_react`).
    let react = |delay_s: f32| {
        let mut react = script_ncs::probes::Asm::default();
        react
            .op(Op::StoreState { bp: 0, sp: 0 })
            .to(Op::Jmp, "delay")
            .op(Op::Const(Const::Int(1)))
            .op(Op::Const(Const::String(REACTED.as_bytes().to_vec())))
            .op(Op::Action {
                routine: 4,
                args: 2,
            })
            .op(Op::Retn)
            .label("delay")
            .op(Op::Const(Const::Float(delay_s)))
            .op(Op::Action {
                routine: 5,
                args: 2,
            })
            .op(Op::Retn);
        react.build()
    };
    let mut nothing = script_ncs::probes::Asm::default();
    nothing.op(Op::Retn);
    crate::probe::library(
        CATALOG,
        [
            ("probe_keep", keep.build()),
            ("probe_destroy", destroy.build()),
            (NOTHING_SCRIPT, nothing.build()),
        ]
        .into_iter()
        .chain(REACTS.map(|react_case| (react_case.script, react(react_case.delay_s))))
        .chain(looks),
    )
}

/// A death script deferring code to its body's take-away (`react`), the
/// body's delay that code's matches (s), and the global the code sets.
struct React {
    script: &'static str,
    delay_s: f32,
}
const REACTS: [React; 2] = [
    React {
        script: "probe_react_2",
        delay_s: 2.0,
    },
    React {
        script: "probe_react_2_5",
        delay_s: 2.5,
    },
];
const REACTED: &str = "reacted";
/// A script that does nothing: enough of them queued spend a step's runs,
/// so a death script runs a step late.
const NOTHING_SCRIPT: &str = "probe_nothing";

/// The looks for the fallen one by its tag (`wave_probes`): each script and
/// the global it sets, just before its body's delay ends (1.9 s after its
/// death), in the step it ends (2 s) and as it fades out after it (2.1 s).
const LOOKS: [(&str, &str); 3] = [
    ("probe_look_before", "seen_before"),
    ("probe_look_at", "seen_at"),
    ("probe_look_after", "seen_after"),
];
const LOOK_STEPS: [u64; 3] = [
    KILL_STEP + 1900 / MSEC as u64,
    KILL_STEP + 2000 / MSEC as u64,
    KILL_STEP + 2100 / MSEC as u64,
];

/// A wave of Sand People on the Dune Sea (`tat_m18aa`, the Czerka miners'
/// ambush): each wave's last death starts a conversation whose script
/// spawns the next wave and, about 3 s later, turns hostile the first four
/// of that tag (`GetObjectByTag("tat18_tusken04", 0..3)`). The dead are found
/// by their tag until their delay ends (TSL's executable removes an object
/// from the module's tag table only as it is destroyed, its destroy event
/// due the delay after its death), then no longer, whether or not their
/// body is still drawn fading: before that, the last wave's bodies took the
/// new wave's places and one of the new Sand People was never made hostile
/// (issue 192). On the proving ground (`ground`): a script's look for the
/// fallen one's tag finds it just before its delay ends and not as it
/// fades after.
///
/// The step its delay ends in, the body is gone to every script that runs
/// after its take-away, those due in that same step too: the executable's
/// destroy event, posted at the death, runs before code deferred at or
/// after the death that falls due with it. Yavin Station's Suvam Tan
/// checks 3 s after each Trandoshan's death (`yav50_suvcustom`, the body's
/// own delay) that none of them is left; while the last one's body was
/// still found in that step, he never thanked the party, never opened his
/// special stash and never talked again (issue 336).
pub fn wave_probes() -> Vec<(&'static str, Result<String, String>)> {
    let seen = (|| -> Result<[Option<i32>; 3], String> {
        let (_, mut world, first) = ground(None)?;
        let player = world
            .snapshot()
            .entities
            .iter()
            .find(|entity| matches!(entity.kind, Kind::Avatar(_)))
            .map(|entity| entity.id.0)
            .ok_or("no player")?;
        for tick in 1..=LOOK_STEPS[2] {
            if tick == KILL_STEP {
                kill(&mut world, first);
            }
            if let Some((script, _)) = LOOK_STEPS
                .iter()
                .zip(LOOKS)
                .find_map(|(step, look)| (*step == tick).then_some(look))
            {
                let mut state = world.script_state().clone();
                state.pending.push_back(crate::script::Pending::new(
                    script,
                    script_ncs::vm::ObjectId(player),
                ));
                world.set_script_state(state);
            }
            crate::step(
                &mut world,
                tick,
                &TickInput::default(),
                MSEC,
                StepReason::Authority,
            );
        }
        let numbers = &world.script_state().numbers;
        Ok(LOOKS.map(|(_, global)| crate::script::global(numbers, global).copied()))
    })();
    let seen = |check: fn([Option<i32>; 3]) -> Result<String, String>| seen.clone().and_then(check);
    vec![
        (
            "dead_found_by_tag_until_their_delay",
            seen(|[before, _, after]| {
                check(
                    (before, after) == (Some(1), Some(0)),
                    format!(
                        "found before the delay ended, then as the body faded: {before:?}, {after:?}"
                    ),
                )
            }),
        ),
        (
            "dead_gone_in_the_step_their_delay_ends",
            seen(|[_, at, _]| {
                check(
                    at == Some(0),
                    format!("found in the step its delay ended: {at:?}"),
                )
            }),
        ),
        (
            "death_script_code_runs_before_the_body_goes",
            reacted(&REACTS[0], MSEC, false),
        ),
        (
            "death_script_code_waits_off_the_step_grid",
            reacted(&REACTS[1], ODD_MSEC, false),
        ),
        (
            "death_script_run_late_code_still_waited_for",
            reacted(&REACTS[0], MSEC, true),
        ),
    ]
}

/// The steps' length (ms) off the 8 ms grid: 2.5 s is no whole number of
/// them, so no step falls on the moment a 2.5 s body delay ends.
const ODD_MSEC: u32 = 7;

/// The fallen one, its body's delay `react`'s and its death script deferring
/// code to that very moment, killed with steps of `msec` ms (the death
/// script run a step late, the step's runs spent, if `late`): that code
/// runs, as both executables run the death script before they post the
/// destroy event (TSL's companions speak up after an innocent's death,
/// `a_gbl_react`), and the body goes once it has run, no sooner than
/// without the script.
fn reacted(react: &React, msec: u32, late: bool) -> Result<String, String> {
    let (ran, gone_at) = taken_away(Some(react.script), react.delay_s, msec, late)?;
    let (_, plain) = taken_away(None, react.delay_s, msec, late)?;
    check(
        ran == Some(1) && gone_at.is_some() && plain.is_some() && gone_at >= plain,
        format!(
            "the deferred code set {ran:?}; the body went at step {gone_at:?}, without the \
             script at step {plain:?}"
        ),
    )
}

/// The fallen one, with the death script `death` if given and a body delay
/// of `delay_s`, killed and stepped past it in steps of `msec` ms (the
/// step's runs spent by queued scripts as it dies, if `late`): the global
/// `REACTED` then, and the step its body was gone in.
fn taken_away(
    death: Option<&str>,
    delay_s: f32,
    msec: u32,
    late: bool,
) -> Result<(Option<i32>, Option<u64>), String> {
    let destroy_ms = (delay_s * 1000.0) as u32;
    let (_, mut world, first) = ground_with(death, destroy_ms, false)?;
    let player = world
        .snapshot()
        .entities
        .iter()
        .find(|entity| matches!(entity.kind, Kind::Avatar(_)))
        .map(|entity| entity.id.0)
        .ok_or("no player")?;
    let mut gone_at = None;
    for tick in 1..=KILL_STEP + u64::from((destroy_ms + 200) / msec) {
        if tick == KILL_STEP {
            kill(&mut world, first);
            if late {
                let mut state = world.script_state().clone();
                let nothing =
                    crate::script::Pending::new(NOTHING_SCRIPT, script_ncs::vm::ObjectId(player));
                state
                    .pending
                    .extend(std::iter::repeat_n(nothing, LATE_RUNS));
                world.set_script_state(state);
            }
        }
        let snapshot = crate::step(
            &mut world,
            tick,
            &TickInput::default(),
            msec,
            StepReason::Authority,
        );
        if gone_at.is_none() && creature(&snapshot, first).is_none() {
            gone_at = Some(tick);
        }
    }
    let ran = crate::script::global(&world.script_state().numbers, REACTED).copied();
    Ok((ran, gone_at))
}

/// More scripts than a step runs (`script::RUNS_PER_STEP`).
const LATE_RUNS: usize = 300;

/// The proving ground with the two creatures added (`probes`), the first
/// one's death script `death` if given, a world on it, and the first one's
/// placement.
fn ground(death: Option<&str>) -> Result<(crate::Level, SimWorld, u32), String> {
    ground_with(death, DELAY_MS, false)
}

/// How long after its death `ground`'s first one is taken away (ms).
const DELAY_MS: u32 = 2000;

/// `ground`, the first one's body taken away `destroy_ms` after its death,
/// its bag's row a corpse if `corpse` (the rancor's, the krayt dragon's).
fn ground_with(
    death: Option<&str>,
    destroy_ms: u32,
    corpse: bool,
) -> Result<(crate::Level, SimWorld, u32), String> {
    use crate::inventory::{Catalog, Held, ItemFacts};
    use crate::world::containers::plain;

    let ground = crate::determinism::proving_ground();
    let mut data = (**ground.module().ok_or("the ground has no module")?).clone();
    let [x, y, z] = data.entry.position;
    let held = |template: &str, slot: Option<u8>, droppable: bool| Held {
        template: template.into(),
        stack: 1,
        slot,
        droppable,
        infinite: false,
    };
    let body = Body {
        appearance: 0,
        size: 3,
        movement: 7,
        walk_mps: 1.7,
        run_mps: 5.4,
        head_arc_h: 0.0,
        bag: 2,
        destroy_ms,
        fade_ms: Some(600),
        bulk: None,
    };
    let fallen = ObjectData {
        inventory: vec![
            held("rifle", Some(4), true),
            held("medpac", None, true),
            held("hide", None, false),
        ],
        body: Some(body),
        scripts: death
            .map(|script| ("ScriptDeath".into(), script.into()))
            .into_iter()
            .collect(),
        ..ObjectData::creature(
            "fallen",
            "fallen",
            [x + 1.5, y, z],
            crate::combat::Sheet::commoner(),
        )
    };
    let kept = ObjectData {
        inventory: vec![held("medpac", None, true)],
        scripts: vec![("ScriptDeath".into(), "probe_keep".into())],
        ..ObjectData::creature(
            "kept",
            "kept",
            [x, y + 3.0, z],
            crate::combat::Sheet::commoner(),
        )
    };
    let first = data.placements.len() as u32;
    data.placements.extend([fallen, kept].map(Placement::Own));
    data.bags = [None, Some(3), Some(33)]
        .map(|appearance| BagRow {
            appearance,
            name: NAME.into(),
            corpse: false,
        })
        .to_vec();
    data.bags[2].corpse = corpse;
    let credits = ItemFacts {
        base_item: crate::inventory::CREDITS,
        stacking: u16::MAX,
        ..plain(CREDITS)
    };
    let items = ["rifle", "medpac", "hide"]
        .map(plain)
        .into_iter()
        .chain([credits]);
    let level = ground
        .with_module(data)
        .with_scripts(keeping_script().with_items(Catalog::new(items)));
    let world = SimWorld::new(
        crate::WorldConfig {
            seed: 1,
            seats: 1,
            wanderers: 0,
            spawn: [0.0; 3],
            yaw: 0.0,
            sheet: crate::combat::Sheet::dev_soldier(),
            guests: crate::Guests::Avatars,
        },
        level.clone(),
    )
    .map_err(|error| error.to_string())?;
    Ok((level, world, first))
}

/// The two creatures from placement `first` on, killed.
fn kill(world: &mut SimWorld, first: u32) {
    let mut creatures = world.world.query::<(&Object, &mut Fighting)>();
    for (_, mut fighting) in creatures
        .iter_mut(&mut world.world)
        .filter(|(object, _)| object.index >= first)
    {
        fighting.0.life = crate::combat::Life::Dead;
        fighting.0.hp = 0;
    }
}

/// The fallen one, its bag's row a corpse, killed and stepped 3 s past its
/// delay, then saved, loaded and stepped on: its body stays in the world,
/// dead and not fading, before the save and after the load. Its remains
/// stand once `BAG_AFTER_MS` has passed after its delay, holding the rifle
/// and the medpac it dropped, and the save keeps them. A corpse row's own
/// model is empty (K1's `plc_bodyranc`, `plc_bodykray`), and the original
/// game's rancor lies in the sewers under its "Remains" (issue 459).
fn corpse_lies_on() -> Result<String, String> {
    let (level, mut world, first) = ground_with(None, DELAY_MS, true)?;
    let mut killed_ms = 0;
    let mut bag_from = None;
    let mut last = None;
    let steps = KILL_STEP + u64::from(DELAY_MS + 3000) / u64::from(MSEC);
    for tick in 1..=steps {
        if tick == KILL_STEP {
            kill(&mut world, first);
        }
        let snapshot = crate::step(
            &mut world,
            tick,
            &TickInput::default(),
            MSEC,
            StepReason::Authority,
        );
        if tick == KILL_STEP {
            killed_ms = snapshot.time_ms;
        }
        if bag_from.is_none()
            && snapshot
                .spawned
                .iter()
                .any(|made| bag_row(&made.template) == Some(2))
        {
            bag_from = Some(snapshot.time_ms);
        }
        last = Some(snapshot);
    }
    let before = last.ok_or("no steps")?;
    let save = crate::Save {
        hz: crate::TICK_HZ,
        level: level.id(),
        snapshot: before.clone(),
        script: world.script_state().clone(),
        stances: world.stance_ids(),
        power_labels: world.power_labels(),
        feat_labels: world.feat_labels(),
        mods: world.saved_mods(),
    };
    let back = crate::Save::decode(&save.encode()).map_err(|error| error.to_string())?;
    let mut loaded = back.world(&level, 1, None)?;
    let mut after = before.clone();
    for tick in steps + 1..=steps + 10 {
        after = crate::step(
            &mut loaded,
            tick,
            &TickInput::default(),
            MSEC,
            StepReason::Authority,
        );
    }
    let lies = |snapshot: &Snapshot| {
        creature(snapshot, first).is_some_and(|body| {
            body.fighter.is_some_and(|fighter| !fighter.alive())
                && body.life_ms.is_none()
                && body.going.is_none()
        })
    };
    let holds = |snapshot: &Snapshot| {
        snapshot
            .spawned
            .iter()
            .find(|made| bag_row(&made.template) == Some(2))
            .map(|made| made.holds.clone())
    };
    let dropped = Some(vec![("rifle".to_string(), 1), ("medpac".to_string(), 1)]);
    let due = killed_ms + u64::from(DELAY_MS + BAG_AFTER_MS);
    check(
        // The first step at or after the wait, which need not fall on the
        // step grid.
        lies(&before)
            && lies(&after)
            && bag_from.is_some_and(|ms| ms >= due && ms < due + u64::from(MSEC))
            && holds(&before) == dropped
            && holds(&after) == dropped,
        format!(
            "killed at {killed_ms} ms: the body lies {} before the save and {} after the \
             load, the remains from {bag_from:?} (due {due}) holding {:?}, then {:?}",
            lies(&before),
            lies(&after),
            holds(&before),
            holds(&after)
        ),
    )
}

/// The player, turned to +X, runs from the entry through where the fallen
/// one lies, 1.5 m on, for `WALK_STEPS` and stands while its body lies: a
/// corpse passes through bodies (JA's `PmoveSingle` takes `CONTENTS_BODY`
/// out of the dead's mask), so it is not shoved along (a Sith thug's on
/// Korriban, pushed 7 m by the player and its remains stood where it was
/// taken, far from where it fell). Whether the player got past it, and
/// how far the body moved while it lay (metres).
fn walked_through() -> Result<(bool, f32), String> {
    let (_, mut world, first) = ground(None)?;
    let delta = world
        .snapshot()
        .entities
        .iter()
        .find_map(|entity| {
            entity
                .player
                .filter(|_| matches!(entity.kind, Kind::Avatar(_)))
        })
        .ok_or("no player")?
        .view_offset;
    let mut lay: Option<[f32; 3]> = None;
    let mut drift = 0.0f32;
    let mut furthest = f32::MIN;
    for tick in 1..=TAKEN_STEP {
        if tick == KILL_STEP {
            kill(&mut world, first);
        }
        let mut input = TickInput::default();
        if (KILL_STEP..KILL_STEP + WALK_STEPS).contains(&tick) {
            input.insert(
                Seat(0),
                crate::Command {
                    angles: [0, 0i16.wrapping_sub(delta[1]), 0],
                    forward: 127,
                    ..crate::Command::default()
                },
            );
        }
        let snapshot = crate::step(&mut world, tick, &input, MSEC, StepReason::Authority);
        if let Some(player) = snapshot
            .entities
            .iter()
            .find(|entity| matches!(entity.kind, Kind::Avatar(_)))
        {
            furthest = furthest.fmax(player.position[0]);
        }
        let Some(body) = creature(&snapshot, first).filter(|_| tick > KILL_STEP) else {
            continue;
        };
        let at = *lay.get_or_insert(body.position);
        drift = drift.fmax(crate::math::length(crate::math::sub(body.position, at)));
    }
    let passed = lay.is_some_and(|lay| furthest > lay[0] + 1.0);
    Ok((passed, drift))
}

fn scenario() -> Result<Ran, String> {
    let (level, mut world, first) = ground(None)?;
    let id_of = |world: &mut SimWorld, index: u32| {
        world
            .world
            .query::<(&Id, &Object)>()
            .iter(&world.world)
            .find(|(_, object)| object.index == index)
            .map(|(id, _)| id.0.0)
    };
    let fallen_id = id_of(&mut world, first).ok_or("no fallen creature")?;
    world
        .world
        .resource_mut::<Scripts>()
        .state
        .add_gold(fallen_id, 25);
    let player = world
        .snapshot()
        .entities
        .iter()
        .find(|entity| matches!(entity.kind, Kind::Avatar(_)))
        .map(|entity| entity.id.0)
        .ok_or("no player")?;
    let mut steps = Vec::new();
    let mut killed_ms = 0;
    let mut lies = [0.0; 3];
    let mut last = None;
    for tick in 1..=STEPS {
        if tick == KILL_STEP {
            kill(&mut world, first);
        }
        if tick == DESTROY_AGAIN_STEP {
            let mut state = world.script_state().clone();
            state.pending.push_back(crate::script::Pending::new(
                "probe_destroy",
                script_ncs::vm::ObjectId(player),
            ));
            world.set_script_state(state);
        }
        let snapshot = crate::step(
            &mut world,
            tick,
            &TickInput::default(),
            MSEC,
            StepReason::Authority,
        );
        if tick == KILL_STEP {
            killed_ms = snapshot.time_ms;
        }
        let body = creature(&snapshot, first);
        if let Some(body) = body {
            lies = body.position;
        }
        steps.push(Step {
            ms: snapshot.time_ms,
            body: body.map(|body| body.life_ms.is_some()),
            bag: snapshot
                .spawned
                .iter()
                .any(|made| bag_row(&made.template).is_some()),
        });
        last = Some(snapshot);
    }
    let snapshot = last.ok_or("no steps")?;
    let instances = crate::Instances::in_snapshot(&level, &snapshot);
    let bags: Vec<u32> = (first + 2..)
        .take(snapshot.spawned.len())
        .filter(|index| {
            instances
                .made_from(*index)
                .is_some_and(|made| bag_row(&made.template).is_some())
        })
        .collect();
    let made = bags.first().and_then(|&index| {
        let entity = snapshot
            .entities
            .iter()
            .find(|entity| entity.kind == Kind::Object(ObjectKind::Placeable, index))?;
        let facts = instances.get(index)?.clone();
        Some((
            index,
            instances.made_from(index)?.clone(),
            (facts, entity.position),
        ))
    });
    let targeted = made.as_ref().and_then(|(index, ..)| {
        crate::target::candidates(&level, &snapshot, None)
            .into_iter()
            .find(|candidate| candidate.index == *index)
            .map(|candidate| candidate.feet)
    });
    let save = crate::Save {
        hz: crate::TICK_HZ,
        level: level.id(),
        snapshot: snapshot.clone(),
        script: world.script_state().clone(),
        stances: world.stance_ids(),
        power_labels: world.power_labels(),
        feat_labels: world.feat_labels(),
        mods: world.saved_mods(),
    };
    let saved = crate::Save::decode(&save.encode())
        .map_err(|error| error.to_string())
        .and_then(|back| {
            let same = back == save;
            let holds = back.script.items.values().any(|item| {
                made.as_ref().is_some_and(|(index, ..)| {
                    id_of_in(&back.snapshot, *index) == Some(item.holder)
                })
            });
            if same && holds {
                Ok(back)
            } else {
                Err(format!("back the same {same}, its remains holding {holds}"))
            }
        });
    let mut loaded = match &saved {
        Ok(back) => back.world(&level, 1, None)?,
        Err(_) => world,
    };
    let index = made.as_ref().map_or(u32::MAX, |(index, ..)| *index);
    let actions: [&[Action]; 4] = [
        &[Action::Open(index), Action::TakeAll(index)],
        &[Action::Close(index)],
        &[],
        &[],
    ];
    let mut last = snapshot.clone();
    for (n, actions) in actions.iter().enumerate() {
        let mut input = TickInput::default();
        for action in *actions {
            input.act(Seat(0), action.clone());
        }
        last = crate::step(
            &mut loaded,
            STEPS + 1 + n as u64,
            &input,
            MSEC,
            StepReason::Authority,
        );
    }
    Ok(Ran {
        killed_ms,
        lies: [
            lies[0],
            lies[1],
            lies[2] + crate::motion::SOLE_Z * collision::UNIT,
        ],
        steps,
        made,
        targeted,
        kept: creature(&snapshot, first + 1).is_some(),
        bags: bags.len(),
        saved: saved.map(|_| ()),
        last,
    })
}

/// The id of object `index` in `snapshot`.
fn id_of_in(snapshot: &Snapshot, index: u32) -> Option<u32> {
    snapshot
        .entities
        .iter()
        .find(|entity| matches!(entity.kind, Kind::Object(_, at) if at == index))
        .map(|entity| entity.id.0)
}
