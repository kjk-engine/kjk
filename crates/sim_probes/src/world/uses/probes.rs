//! The probes of `uses` (`kjk sim probes`).

use crate::action::{Action, Verb};
use crate::input::Seat;
use crate::module::{ObjectKind, Opens};

/// A point of the proving ground's floor on its own axes
/// (`determinism::ground_point`).
fn floor_at([x, y]: [f32; 2]) -> [f32; 3] {
    crate::determinism::ground_point(x, y, 0.0)
}

/// The probe's scripts, each telling its subject's user something
/// (`SendMessageToPC(<getter>(), words)`), by catalog routine.
const CATALOG: &str = r#"
// 0
void SendMessageToPC(object oPlayer, string szMessage);
// 1
object GetLastOpenedBy();
// 2
object GetLastClosedBy();
// 3
object GetLastUsedBy();
// 4
object GetLastSpeaker();
// 5
object GetClickingObject();
"#;
const SAYS: [(&str, u16, &str); 8] = [
    ("probe_opened", 1, "opened"),
    ("probe_closed", 2, "closed"),
    ("probe_failed", 1, "failed"),
    ("probe_used", 3, "used"),
    ("probe_hidden", 3, "hidden"),
    ("probe_talk", 4, "talked"),
    ("probe_click", 5, "clicked"),
    ("probe_across", 4, "across"),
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
    crate::probe::library(CATALOG, says)
}

/// The proving ground's door, and the objects added after its trigger.
const GATE: u32 = 0;
const CHEST: u32 = 2;
const SAFE: u32 = 3;
const PANEL: u32 = 4;
const TALKER: u32 = 5;
const HIDDEN: u32 = 6;
/// K1's containers, which have no fail-to-open script: a locked one with
/// a use script (Taris's sealed strongbox), an open one (Dantooine's dead
/// settler, whose `OnUsed` writes the journal).
const STRONGBOX: u32 = 7;
const CASKET: u32 = 8;
/// A creature behind the wall, within a talk's reach of `BY_WALL`: one
/// across a counter (Dantooine's Administrator behind her desk).
const ACROSS: u32 = 9;

/// Where the player stands for a step, on the ground's own axes (metres
/// from the doorway's middle; x through the door, y along the wall).
const FAR: [f32; 2] = [-4.0, 0.0];
const NEAR: [f32; 2] = [-1.2, 0.0];
const IN_DOORWAY: [f32; 2] = [0.0, 0.0];
const BY_WALL: [f32; 2] = [-0.6, 3.0];
const PAST_WALL: [f32; 2] = [1.0, 2.0];
const BY_TALKER: [f32; 2] = [-2.5, 1.0];

/// A step: where seat 0 stands, whether it is down, and its Uses.
type Step = ([f32; 2], bool, &'static [(u32, Verb)]);

const STEPS: [Step; 18] = [
    (FAR, false, &[(GATE, Verb::Open)]),
    (NEAR, false, &[(GATE, Verb::Open)]),
    (NEAR, false, &[(GATE, Verb::Open)]),
    (NEAR, false, &[(GATE, Verb::Close)]),
    (NEAR, false, &[(CHEST, Verb::Open)]),
    (NEAR, false, &[(SAFE, Verb::Open)]),
    (NEAR, false, &[(PANEL, Verb::Use)]),
    (NEAR, false, &[(TALKER, Verb::Talk)]),
    (BY_WALL, false, &[(HIDDEN, Verb::Use)]),
    (PAST_WALL, false, &[(HIDDEN, Verb::Use)]),
    (NEAR, false, &[(GATE, Verb::Open), (99, Verb::Open)]),
    (IN_DOORWAY, false, &[(GATE, Verb::Close)]),
    (
        BY_TALKER,
        false,
        &[(TALKER, Verb::Use), (SAFE, Verb::Use), (PANEL, Verb::Talk)],
    ),
    (NEAR, false, &[(TALKER, Verb::Talk)]),
    (NEAR, false, &[(STRONGBOX, Verb::Open)]),
    (NEAR, false, &[(CASKET, Verb::Open)]),
    (BY_WALL, false, &[(ACROSS, Verb::Talk)]),
    (NEAR, true, &[(PANEL, Verb::Use)]),
];

/// The step before which the talker dies.
const TALKER_DIES: usize = 13;

type Ran = (
    Vec<crate::Snapshot>,
    Vec<(usize, Seat, crate::notice::Notice)>,
    super::super::Level,
    Vec<Vec<super::super::UseHeard>>,
);

fn scenario() -> Result<Ran, String> {
    use crate::module::{ObjectData, Placement};
    use crate::{StepReason, TickInput, WorldConfig};

    let ground = crate::determinism::proving_ground();
    let mut data = (**ground.module().ok_or("the ground has no module")?).clone();
    let Some(Placement::Own(gate)) = data.placements.first_mut() else {
        return Err("the ground's first object is not its door".into());
    };
    gate.scripts = vec![
        ("OnOpen".into(), "probe_opened".into()),
        ("OnClosed".into(), "probe_closed".into()),
        ("OnClick".into(), "probe_click".into()),
    ];
    let thing = |kind, tag: &str, at, hook: &str, script: &str| ObjectData {
        kind,
        tag: tag.into(),
        useable: true,
        scripts: if hook.is_empty() {
            Vec::new()
        } else {
            vec![(hook.into(), script.into())]
        },
        ..ObjectData::unknown(tag, floor_at(at), 0.0)
    };
    let medpac = crate::inventory::Held {
        template: "medpac".into(),
        stack: 1,
        slot: None,
        droppable: true,
        infinite: false,
    };
    data.placements.extend(
        [
            ObjectData {
                container: true,
                inventory: vec![medpac],
                ..thing(ObjectKind::Placeable, "chest", [-2.0, -1.5], "", "")
            },
            ObjectData {
                container: true,
                opens: Opens::Locked,
                scripts: vec![
                    ("OnFailToOpen".into(), "probe_failed".into()),
                    ("OnUsed".into(), "probe_used".into()),
                ],
                ..thing(ObjectKind::Placeable, "safe", [-2.0, 1.5], "", "")
            },
            thing(
                ObjectKind::Placeable,
                "panel",
                [-1.2, -1.0],
                "OnUsed",
                "probe_used",
            ),
            thing(
                ObjectKind::Creature,
                "talker",
                [-3.5, 2.0],
                "ScriptDialogue",
                "probe_talk",
            ),
            thing(
                ObjectKind::Placeable,
                "hidden",
                [1.5, 3.0],
                "OnUsed",
                "probe_hidden",
            ),
            ObjectData {
                container: true,
                opens: Opens::Locked,
                ..thing(
                    ObjectKind::Placeable,
                    "strongbox",
                    [-2.4, 0.6],
                    "OnUsed",
                    "probe_used",
                )
            },
            ObjectData {
                container: true,
                ..thing(
                    ObjectKind::Placeable,
                    "casket",
                    [-2.4, -0.6],
                    "OnUsed",
                    "probe_used",
                )
            },
            thing(
                ObjectKind::Creature,
                "across",
                [1.0, 2.6],
                "ScriptDialogue",
                "probe_across",
            ),
        ]
        .map(Placement::Own),
    );
    let level = ground.with_module(data).with_scripts(library());
    let kept = level.clone();
    let mut world = super::super::SimWorld::new(
        WorldConfig {
            seed: 1,
            seats: 1,
            wanderers: 0,
            spawn: [0.0; 3],
            yaw: 0.0,
            sheet: crate::combat::Sheet::dev_soldier(),
            guests: crate::Guests::Avatars,
        },
        level,
    )
    .map_err(|error| error.to_string())?;
    let mut snapshots = Vec::new();
    let mut notices = Vec::new();
    let mut heard = Vec::new();
    for (step, (stand, down, uses)) in STEPS.iter().enumerate() {
        let mut players = world.world.query::<(
            &super::super::Avatar,
            &mut super::super::Player,
            &mut super::super::Fighting,
        )>();
        for (_, mut player, mut fighting) in players.iter_mut(&mut world.world) {
            let at = floor_at(*stand);
            player.0.origin[0] = at[0] / collision::UNIT;
            player.0.origin[1] = at[1] / collision::UNIT;
            if *down {
                fighting.0.life = crate::combat::Life::Dead;
            }
        }
        if step == TALKER_DIES {
            let mut creatures = world
                .world
                .query::<(&super::super::Object, &mut super::super::Fighting)>();
            for (object, mut fighting) in creatures.iter_mut(&mut world.world) {
                if object.index == TALKER {
                    fighting.0.life = crate::combat::Life::Dead;
                }
            }
        }
        let mut input = TickInput::default();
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
                .map(|(seat, notice)| (step, seat, notice)),
        );
        heard.push(world.uses_heard());
    }
    Ok((snapshots, notices, kept, heard))
}

/// The checks of using (see the module documentation), on the proving
/// ground with a container, a locked one, a panel, a creature that talks
/// and a panel behind the wall added. For the approved test `use_actions`.
pub fn probes() -> Vec<(&'static str, Result<String, String>)> {
    use crate::notice::Notice;
    let check = |ok: bool, what: String| if ok { Ok(what) } else { Err(what) };
    let round_trips = Verb::ALL.iter().all(|&verb| {
        let action = Action::Use { object: 7, verb };
        Action::from_bytes(&action.to_bytes()).as_ref() == Ok(&action)
    });
    let mut checks = vec![(
        "wire_round_trip",
        check(round_trips, format!("{:?}", Verb::ALL)),
    )];
    let (snapshots, notices, level, heard) = match scenario() {
        Ok(ran) => ran,
        Err(why) => {
            checks.push(("use_scenario", Err(why)));
            return checks;
        }
    };
    let again = scenario().map(|(snapshots, ..)| snapshots.last().map(crate::Snapshot::hash));
    let mut targets: Vec<u32> = snapshots.last().map_or(Vec::new(), |last| {
        crate::target::candidates(&level, last, None)
            .iter()
            .map(|candidate| candidate.index)
            .collect()
    });
    targets.sort();
    // The creature across made a companion (led by the first seat, then
    // driven by a second): still a target, picked only ahead; never the
    // target of the player whose body it is.
    let companion = |driven: bool, me: bool| {
        let mut last = snapshots.last()?.clone();
        let body = last.entities.iter_mut().find(|entity| {
            matches!(entity.kind, crate::Kind::Object(ObjectKind::Creature, i) if i == ACROSS)
        })?;
        let mind = &mut body.fighter.as_mut()?.mind;
        if driven {
            mind.driver = Some(Seat(1));
        } else {
            mind.leader = Some(Seat(0));
        }
        let id = body.id;
        crate::target::candidates(&level, &last, me.then_some(id))
            .into_iter()
            .find(|candidate| candidate.index == ACROSS)
            .map(|candidate| candidate.ahead)
    };
    let companions =
        [(false, false), (true, false), (true, true)].map(|(driven, me)| companion(driven, me));
    // The gate stands open at the end: no pick volume fills its doorway.
    let open_gate = snapshots.last().and_then(|last| {
        crate::target::candidates(&level, last, None)
            .into_iter()
            .find(|candidate| candidate.index == GATE)
            .map(|candidate| candidate.radius)
    });
    let state = |step: usize, index: u32| {
        snapshots.get(step).and_then(|snapshot| {
            snapshot
                .entities
                .iter()
                .find(|entity| matches!(entity.kind, crate::Kind::Object(_, i) if i == index))
                .and_then(|entity| entity.object)
        })
    };
    let said = |step: usize, words: &str| {
        notices
            .iter()
            .any(|(at, _, notice)| *at == step && *notice == Notice::Said(words.into()))
    };
    let said_ever = |words: &str| {
        notices
            .iter()
            .filter(|(_, _, notice)| *notice == Notice::Said(words.into()))
            .count()
    };
    let gate = |step| state(step, GATE).map(|object| object.state);
    // What the step heard used (`SimWorld::uses_heard`), by object number,
    // each by the player.
    let came = |step: usize| -> Vec<(u32, super::super::UseCame)> {
        let (Some(snapshot), Some(heard)) = (snapshots.get(step), heard.get(step)) else {
            return Vec::new();
        };
        let player = snapshot.own(Seat(0)).map(|own| own.id);
        heard
            .iter()
            .filter(|use_heard| Some(use_heard.by) == player)
            .filter_map(|use_heard| match snapshot.get(use_heard.object)?.kind {
                crate::Kind::Object(_, index) => Some((index, use_heard.came)),
                _ => None,
            })
            .collect()
    };
    let told_locked = |step: usize| {
        let locked = Notice::Line(super::super::locks::lines::LOCKED);
        notices.contains(&(step, Seat(0), locked))
    };
    checks.extend([
        (
            "out_of_reach",
            check(
                gate(0) == Some(0) && !said(0, "opened"),
                format!("gate {:?}", gate(0)),
            ),
        ),
        (
            "opens",
            check(
                gate(1) == Some(1) && said(1, "opened"),
                format!("gate {:?}", gate(1)),
            ),
        ),
        (
            "stale_verb",
            // The gate's later reopening, after the player closed it, is
            // quiet (`QUIRKS.md` Q-0330a).
            check(said_ever("opened") == 1, format!("{notices:?}")),
        ),
        (
            "click_open_door",
            check(
                said(2, "clicked") && said_ever("clicked") == 1,
                format!("{notices:?}"),
            ),
        ),
        (
            "closes",
            check(
                gate(3) == Some(0) && said(3, "closed"),
                format!("gate {:?}", gate(3)),
            ),
        ),
        (
            "container_opens",
            check(
                state(4, CHEST).is_some_and(|chest| chest.tenants & 1 != 0),
                format!("chest {:?}", state(4, CHEST)),
            ),
        ),
        (
            "locked_fails",
            check(
                said(5, "failed")
                    && told_locked(5)
                    && state(5, SAFE).is_some_and(|safe| safe.state == 0),
                format!("{notices:?}"),
            ),
        ),
        (
            "placeable_used",
            check(said(6, "used"), format!("{notices:?}")),
        ),
        (
            "talk_reach",
            check(said(7, "talked"), format!("{notices:?}")),
        ),
        (
            "wall_hides",
            check(
                !said(8, "hidden") && said(9, "hidden"),
                format!("{notices:?}"),
            ),
        ),
        (
            "unknown_object",
            check(gate(10) == Some(1), format!("gate {:?}", gate(10))),
        ),
        (
            "close_blocked",
            check(
                gate(11) == Some(1) && !said(11, "closed"),
                format!("gate {:?}", gate(11)),
            ),
        ),
        (
            "verb_must_fit",
            check(
                !said(12, "used") && !said(12, "talked") && !said(12, "failed"),
                format!("{notices:?}"),
            ),
        ),
        (
            "no_talking_to_the_dead",
            check(!said(13, "talked"), format!("{notices:?}")),
        ),
        (
            "locked_container_used",
            check(
                said(14, "used")
                    && !told_locked(14)
                    && state(14, STRONGBOX).is_some_and(|strongbox| strongbox.tenants == 0),
                format!("{:?} {notices:?}", state(14, STRONGBOX)),
            ),
        ),
        (
            "container_opens_used",
            check(
                said(15, "used") && state(15, CASKET).is_some_and(|casket| casket.tenants & 1 != 0),
                format!("{:?} {notices:?}", state(15, CASKET)),
            ),
        ),
        (
            "dead_refused",
            check(!said(17, "used"), format!("{notices:?}")),
        ),
        (
            "talk_needs_no_sight",
            check(said(16, "across"), format!("{notices:?}")),
        ),
        ("uses_heard", {
            use super::super::UseCame::{Clicked, Opened, Refused, Used};
            let heard: Vec<_> = [0, 1, 2, 4, 5, 6, 7, 8, 9].map(came).to_vec();
            check(
                heard
                    == [
                        vec![],
                        vec![(GATE, Opened)],
                        vec![(GATE, Clicked)],
                        vec![(CHEST, Opened)],
                        vec![(SAFE, Refused)],
                        vec![(PANEL, Used)],
                        vec![(TALKER, Used)],
                        vec![],
                        vec![(HIDDEN, Used)],
                    ],
                format!("{heard:?}"),
            )
        }),
        (
            "target_open_door_no_volume",
            check(open_gate == Some(0.0), format!("{open_gate:?}")),
        ),
        (
            "target_candidates",
            check(
                targets == [GATE, CHEST, SAFE, PANEL, HIDDEN, STRONGBOX, CASKET, ACROSS],
                format!("{targets:?}"),
            ),
        ),
        (
            "target_companions",
            check(
                companions == [Some(true), Some(true), None],
                format!("{companions:?}"),
            ),
        ),
        (
            "same_every_run",
            check(
                again
                    .as_ref()
                    .is_ok_and(|hash| *hash == snapshots.last().map(crate::Snapshot::hash)),
                format!("{again:?}"),
            ),
        ),
    ]);
    checks.push(("talk_across_height", across_height()));
    checks.push(("use_from_action_point", action_point()));
    checks.push(("use_reached_at_action_point", reach_to_action_point()));
    checks.push(("use_reached_at_drawn_shape", reach_to_drawn_shape()));
    checks.extend(crate::target::probes());
    checks
}

/// Checks that a living speaking creature paralyzed (as Bastila and Carth
/// on the Leviathan via `EffectCutSceneParalyze`) cannot be talked to by
/// the player (`may_use` false, `Action::Use` and `buttons::USE` ignored,
/// `Choice::Talk` omitted), while scripted `ActionStartConversation`
/// still runs and lifting paralysis restores player talk.
pub fn paralyzed_talker_probes() -> Vec<(&'static str, Result<String, String>)> {
    use crate::input::{Command, buttons};
    use crate::module::{ObjectData, Placement};
    use crate::notice::Notice;
    use crate::target::Choice;
    use crate::{StepReason, TickInput, WorldConfig};
    use fmt_odyssey::ncs::{Const, Op};
    use script_ncs::probes::Asm;

    let check = |ok: bool, what: String| if ok { Ok(what) } else { Err(what) };
    let mut checks = Vec::new();

    let catalog = r#"
// 0
void SendMessageToPC(object oPlayer, string szMessage);
// 1
object GetLastSpeaker();
// 2
effect EffectCutSceneParalyze();
// 3
void ApplyEffectToObject(int nDurationType, effect eEffect, object oTarget, float fDuration = 0.0f);
// 4
object GetFirstPC();
// 5
void ActionStartConversation(object oObjectToConverse, string sDialogResRef = "", int bPrivateConversation = FALSE, int nConversationType = 0, int bIgnoreStartRange = FALSE, string sNameObjectToIgnore1 = "", string sNameObjectToIgnore2 = "", string sNameObjectToIgnore3 = "", string sNameObjectToIgnore4 = "", string sNameObjectToIgnore5 = "", string sNameObjectToIgnore6 = "", int bUseLeader = FALSE, int nBarkX = -1, int nBarkY = -1, int bDontClearAllActions = 0);
// 6
object GetObjectByTag(string sTag, int nNth = 0);
// 7
event EventUserDefined(int nUserDefinedEventNumber);
// 8
void SignalEvent(object oObject, event evToRun);
"#;
    let mut talk = Asm::default();
    talk.op(Op::Const(Const::String(b"talked".to_vec())))
        .op(Op::Action {
            routine: 4,
            args: 0,
        })
        .op(Op::Action {
            routine: 0,
            args: 2,
        })
        .op(Op::Retn);

    let mut stun = Asm::default();
    stun.op(Op::Const(Const::Float(3.0)))
        .op(Op::Const(Const::Object(0)))
        .op(Op::Action {
            routine: 2,
            args: 0,
        })
        .op(Op::Const(Const::Int(1)))
        .op(Op::Action {
            routine: 3,
            args: 4,
        })
        .op(Op::Retn);

    let mut scripted = Asm::default();
    scripted
        .op(Op::Const(Const::Int(0)))
        .op(Op::Const(Const::Int(-1)))
        .op(Op::Const(Const::Int(-1)))
        .op(Op::Const(Const::Int(0)))
        .op(Op::Const(Const::String(Vec::new())))
        .op(Op::Const(Const::String(Vec::new())))
        .op(Op::Const(Const::String(Vec::new())))
        .op(Op::Const(Const::String(Vec::new())))
        .op(Op::Const(Const::String(Vec::new())))
        .op(Op::Const(Const::String(Vec::new())))
        .op(Op::Const(Const::Int(0)))
        .op(Op::Const(Const::Int(0)))
        .op(Op::Const(Const::Int(0)))
        .op(Op::Const(Const::String(b"cutscene".to_vec())))
        .op(Op::Action {
            routine: 4,
            args: 0,
        })
        .op(Op::Action {
            routine: 5,
            args: 15,
        })
        .op(Op::Retn);

    let mut signal = Asm::default();
    signal
        .op(Op::Const(Const::Int(42)))
        .op(Op::Action {
            routine: 7,
            args: 1,
        })
        .op(Op::Const(Const::Int(0)))
        .op(Op::Const(Const::String(b"frozen".to_vec())))
        .op(Op::Action {
            routine: 6,
            args: 2,
        })
        .op(Op::Action {
            routine: 8,
            args: 2,
        })
        .op(Op::Retn);

    let root = fmt_odyssey::gff::GffStruct {
        id: 0,
        fields: vec![
            fmt_odyssey::gff::GffField {
                label: b"StartingList".to_vec(),
                value: fmt_odyssey::gff::GffValue::List(vec![fmt_odyssey::gff::GffStruct {
                    id: 0,
                    fields: vec![fmt_odyssey::gff::GffField {
                        label: b"Index".to_vec(),
                        value: fmt_odyssey::gff::GffValue::Dword(0),
                    }],
                }]),
            },
            fmt_odyssey::gff::GffField {
                label: b"EntryList".to_vec(),
                value: fmt_odyssey::gff::GffValue::List(vec![fmt_odyssey::gff::GffStruct {
                    id: 0,
                    fields: vec![
                        fmt_odyssey::gff::GffField {
                            label: b"Text".to_vec(),
                            value: fmt_odyssey::gff::GffValue::LocString(
                                fmt_odyssey::gff::LocString {
                                    strref: u32::MAX,
                                    strings: vec![(0, b"Hello.".to_vec())],
                                },
                            ),
                        },
                        fmt_odyssey::gff::GffField {
                            label: b"Script".to_vec(),
                            value: fmt_odyssey::gff::GffValue::ResRef(b"probe_talk".to_vec()),
                        },
                        fmt_odyssey::gff::GffField {
                            label: b"Delay".to_vec(),
                            value: fmt_odyssey::gff::GffValue::Dword(0),
                        },
                    ],
                }]),
            },
        ],
    };
    let dlg = fmt_odyssey::dlg::Dlg::read(&root);

    let library = crate::probe::library(
        catalog,
        [
            ("probe_talk", talk.build()),
            ("probe_stun", stun.build()),
            ("probe_scripted", scripted.build()),
            ("probe_signal", signal.build()),
        ],
    )
    .with_dialogues(
        [("cutscene".into(), dlg)].into(),
        std::collections::BTreeMap::new(),
    );

    let ground = crate::determinism::proving_ground();
    let mut data = match ground.module() {
        Some(m) => (**m).clone(),
        None => return vec![("paralyzed_talker_setup", Err("no module".into()))],
    };
    let npc_index = data.placements.len() as u32;
    let talker_facts = ObjectData {
        kind: ObjectKind::Creature,
        tag: "frozen".into(),
        useable: true,
        scripts: vec![
            ("ScriptDialogue".into(), "probe_talk".into()),
            ("ScriptSpawn".into(), "probe_stun".into()),
            ("ScriptUserDefine".into(), "probe_scripted".into()),
        ],
        ..ObjectData::unknown("frozen", floor_at([-2.0, 0.0]), 0.0)
    };
    data.placements.push(Placement::Own(talker_facts.clone()));
    let panel_index = data.placements.len() as u32;
    data.placements.push(Placement::Own(ObjectData {
        kind: ObjectKind::Placeable,
        tag: "scripted_panel".into(),
        useable: true,
        scripts: vec![("OnUsed".into(), "probe_signal".into())],
        ..ObjectData::unknown("scripted_panel", floor_at([-4.5, 0.0]), 0.0)
    }));
    let level = ground.with_module(data).with_scripts(library);

    let mut world = match super::super::SimWorld::new(
        WorldConfig {
            seed: 1,
            seats: 1,
            wanderers: 0,
            spawn: floor_at([-3.2, 0.0]),
            yaw: crate::determinism::TURN_DEGREES,
            sheet: crate::combat::Sheet::dev_soldier(),
            guests: crate::Guests::Avatars,
        },
        level,
    ) {
        Ok(world) => world,
        Err(error) => return vec![("paralyzed_talker_world", Err(error.to_string()))],
    };

    // Step 1-2: ScriptSpawn (`probe_stun`) applies EffectCutSceneParalyze.
    let mut step_num = 1u64;
    let empty = TickInput::default();
    let snap1 = crate::step(&mut world, step_num, &empty, 8, StepReason::Authority);
    let _ = world.take_notices();
    step_num += 1;
    let snap2 = crate::step(&mut world, step_num, &empty, 8, StepReason::Authority);
    let _ = world.take_notices();

    let npc_entity = snap2
        .entities
        .iter()
        .find(|e| matches!(e.kind, crate::Kind::Object(ObjectKind::Creature, i) if i == npc_index));
    let is_stunned = npc_entity
        .and_then(|e| e.fighter)
        .is_some_and(|f| f.force.stunned(snap2.time_ms));
    let targetable = crate::target::candidates(world.level(), &snap2, None)
        .iter()
        .any(|c| c.index == npc_index);
    checks.push((
        "paralyzed_npc_still_targetable",
        check(
            is_stunned && targetable,
            format!("stunned={is_stunned}, targetable={targetable}"),
        ),
    ));

    let player_motion = snap1
        .own(Seat(0))
        .and_then(|e| e.player)
        .unwrap_or(crate::motion::MotionState::standing([0.0; 3], 0.0));
    let choices_while_paralyzed = crate::target::choices(
        ObjectKind::Creature,
        &talker_facts,
        crate::snapshot::ObjectState::default(),
        false,
        true,
        None,
        None,
    );
    let may_use_while_paralyzed = world.may_use(&player_motion, npc_index, Verb::Talk);
    checks.push((
        "paralyzed_npc_may_use_refused",
        check(
            !may_use_while_paralyzed && choices_while_paralyzed.is_empty(),
            format!("may_use={may_use_while_paralyzed}, choices={choices_while_paralyzed:?}"),
        ),
    ));

    // Try Action::Use { Verb::Talk } while paralyzed.
    step_num += 1;
    let mut use_input = TickInput::default();
    use_input.act(
        Seat(0),
        Action::Use {
            object: npc_index,
            verb: Verb::Talk,
        },
    );
    crate::step(&mut world, step_num, &use_input, 8, StepReason::Authority);
    let talk_on_action = world
        .take_notices()
        .iter()
        .any(|(_, n)| *n == Notice::Said("talked".into()));

    // Try pressing buttons::USE facing the paralyzed NPC.
    step_num += 1;
    let mut key_input = TickInput::default();
    key_input.insert(
        Seat(0),
        Command {
            angles: [
                0,
                crate::math::degrees_to_short(crate::determinism::TURN_DEGREES),
                0,
            ],
            buttons: buttons::USE,
            ..Command::default()
        },
    );
    crate::step(&mut world, step_num, &key_input, 8, StepReason::Authority);
    let talk_on_key = world
        .take_notices()
        .iter()
        .any(|(_, n)| *n == Notice::Said("talked".into()));
    checks.push((
        "paralyzed_npc_player_talk_blocked",
        check(
            !talk_on_action && !talk_on_key,
            format!("talk_on_action={talk_on_action}, talk_on_key={talk_on_key}"),
        ),
    ));

    // Release buttons::USE before testing scripted start and recovery.
    step_num += 1;
    crate::step(&mut world, step_num, &empty, 8, StepReason::Authority);
    let _ = world.take_notices();

    // Scripted ActionStartConversation must still work while paralyzed.
    step_num += 1;
    let mut panel_input = TickInput::default();
    panel_input.act(
        Seat(0),
        Action::Use {
            object: panel_index,
            verb: Verb::Use,
        },
    );
    crate::step(&mut world, step_num, &panel_input, 8, StepReason::Authority);
    let mut scripted_ok = world
        .take_notices()
        .iter()
        .any(|(_, n)| *n == Notice::Said("talked".into()));
    for _ in 0..4 {
        step_num += 1;
        crate::step(&mut world, step_num, &empty, 8, StepReason::Authority);
        scripted_ok |= world
            .take_notices()
            .iter()
            .any(|(_, n)| *n == Notice::Said("talked".into()));
    }
    checks.push((
        "paralyzed_npc_scripted_talk_allowed",
        check(scripted_ok, format!("scripted_ok={scripted_ok}")),
    ));

    // Advance past the one-node scripted conversation and the 3.0s temporary
    // paralysis effect so the NPC recovers naturally.
    let mut after_wait = None;
    for _ in 0..50 {
        step_num += 1;
        after_wait = Some(crate::step(
            &mut world,
            step_num,
            &empty,
            100,
            StepReason::Authority,
        ));
        let _ = world.take_notices();
    }
    let recovered_stun = after_wait
        .as_ref()
        .and_then(|snap| {
            snap.entities
                .iter()
                .find(|e| matches!(e.kind, crate::Kind::Object(ObjectKind::Creature, i) if i == npc_index))
                .and_then(|e| e.fighter)
                .map(|f| f.force.stunned(snap.time_ms))
        })
        .unwrap_or(true);

    step_num += 1;
    crate::step(&mut world, step_num, &use_input, 8, StepReason::Authority);
    let recovered_talk = world
        .take_notices()
        .iter()
        .any(|(_, n)| *n == Notice::Said("talked".into()));
    let choices_after_recovery = crate::target::choices(
        ObjectKind::Creature,
        &talker_facts,
        crate::snapshot::ObjectState::default(),
        false,
        false,
        None,
        None,
    );
    checks.push((
        "unparalyzed_npc_player_talk_restored",
        check(
            !recovered_stun && recovered_talk && choices_after_recovery == vec![Choice::Talk],
            format!(
                "stunned={recovered_stun}, recovered_talk={recovered_talk}, choices={choices_after_recovery:?}"
            ),
        ),
    ));

    checks
}

/// How far above the player a ledge's speaker stands (metres): Dxun's
/// Kumus on his ridge, 6.7 m over the path below it.
const LEDGE_M: f32 = 6.7;

/// A creature on a ledge `LEDGE_M` above, within a talk's reach across
/// the floor, is talked to (`may_use`: the reach is flat, as reone's
/// conversation walk measures it); a placeable as high is out of reach,
/// and so is the same creature a step beyond the reach.
fn across_height() -> Result<String, String> {
    let level = crate::determinism::proving_ground();
    let me = floor_at(NEAR);
    let player = crate::motion::MotionState::standing(me.map(|v| v / collision::UNIT), 0.0);
    let reach = super::reach(ObjectKind::Creature, Verb::Talk);
    let up = |ahead: f32| [me[0] + ahead, me[1], me[2] + LEDGE_M];
    let may = |at: [f32; 3], kind, verb| {
        let creature = (kind == ObjectKind::Creature).then_some(at);
        let target = super::Target::new(TALKER, creature, at);
        super::may_use(&level, None, &player, &target, kind, verb)
    };
    let talked = may(up(reach - 0.5), ObjectKind::Creature, Verb::Talk);
    let used = may(up(0.5), ObjectKind::Placeable, Verb::Use);
    let beyond = may(up(reach + 0.5), ObjectKind::Creature, Verb::Talk);
    let what = format!("talked {talked}, placeable used {used}, beyond reach {beyond}");
    if talked && !used && !beyond {
        Ok(what)
    } else {
        Err(what)
    }
}

/// A container behind the wall, within reach of `BY_WALL`, its action
/// point (`ObjectData::use_points`) on the player's side: used from there,
/// the line of sight ending at that point (`Target::aimed`, TSL's
/// `CSWSCreature::GetIsInUseRange`), as Korriban's Lonna Vash is searched
/// from beside the force cage round her; the same container with no action
/// point is not, its middle hidden by the wall.
fn action_point() -> Result<String, String> {
    used_by_its_action_point(BY_WALL, [1.5, 3.0], [-0.3, 3.0])
}

/// A container 3.5 m from the player, past a use's reach, its action point
/// 1 m from the player: in reach measured to that point (`Target::aimed`,
/// `ObjectData::use_distance`, as TSL's `CSWSCreature::GetIsInUseRange`
/// measures to `GetUseRange`'s point), as Peragus's broken droid in the
/// hangar is used from its action point 3 m from where it stands; the same
/// container with no action point is not.
fn reach_to_action_point() -> Result<String, String> {
    used_by_its_action_point([-3.0, -1.5], [-3.0, 2.0], [-3.0, -0.5])
}

/// A placeable at the origin whose drawn shape stands out 3 m toward the
/// player, who stands 3.5 m from where it stands and 0.5 m from the shape:
/// in reach measured to the shape's surface (`body_point`), as the Ebon
/// Hawk's hyperdrive is used from where its model stops the player; the
/// same placeable without a drawn shape is not.
fn reach_to_drawn_shape() -> Result<String, String> {
    use collision::{Contents, LevelBuilder, Tag};
    let level_of = |shaped: bool| {
        let mut builder = LevelBuilder::new();
        builder.aabb(
            [-10.0, -10.0, -0.2],
            [10.0, 10.0, 0.0],
            Tag::level(Contents::SOLID, 1),
        );
        if shaped {
            builder.aabb(
                [-0.5, -1.0, 0.0],
                [3.0, 1.0, 1.5],
                Tag {
                    entity: Some(0),
                    states: 1,
                    ..Tag::level(Contents::SHAPE | Contents::NONWALK, 0)
                },
            );
        }
        super::super::Level::new(
            "shaped",
            std::sync::Arc::new(builder.build()),
            std::sync::Arc::new(crate::motion::AnimTable::stand_in()),
        )
    };
    let me = [3.5, 0.0, 0.0];
    let player = crate::motion::MotionState::standing(me.map(|v| v / collision::UNIT), 0.0);
    let facts = crate::module::ObjectData::bare(ObjectKind::Placeable, "hyperdrive", [0.0; 3]);
    let may = |shaped: bool| {
        let level = level_of(shaped);
        let target =
            super::Target::new(0, None, [0.0; 3]).aimed(&level, ObjectKind::Placeable, &facts, me);
        super::may_use(
            &level,
            None,
            &player,
            &target,
            ObjectKind::Placeable,
            Verb::Use,
        )
    };
    let (shaped, bare) = (may(true), may(false));
    let what = format!("with a drawn shape {shaped}, without {bare}");
    if shaped && !bare { Ok(what) } else { Err(what) }
}

/// Whether a container placed at `placed`, opened by the player at `me`
/// (the ground's own axes), may be used with its action point at `point`
/// and not without one.
fn used_by_its_action_point(
    me: [f32; 2],
    placed: [f32; 2],
    point: [f32; 2],
) -> Result<String, String> {
    let level = crate::determinism::proving_ground();
    let (me, placed, point) = (floor_at(me), floor_at(placed), floor_at(point));
    let player = crate::motion::MotionState::standing(me.map(|v| v / collision::UNIT), 0.0);
    let mut chest = crate::module::ObjectData::bare(ObjectKind::Placeable, "chest", placed);
    chest.container = true;
    let may = |facts: &crate::module::ObjectData| {
        let target = super::Target::new(HIDDEN, None, placed).aimed(
            &level,
            ObjectKind::Placeable,
            facts,
            me,
        );
        super::may_use(
            &level,
            None,
            &player,
            &target,
            ObjectKind::Placeable,
            Verb::Open,
        )
    };
    let bare = may(&chest);
    chest.use_points = vec![std::array::from_fn(|axis| point[axis] - placed[axis])];
    let aimed = may(&chest);
    let what = format!("with an action point {aimed}, without {bare}");
    if aimed && !bare { Ok(what) } else { Err(what) }
}

/// The NPC probe's routines (`script_probes`).
const NPC_CATALOG: &str = r#"
// 0
void SendMessageToPC(object oPlayer, string szMessage);
// 1
object GetLastUsedBy();
// 2
string GetTag(object oObject);
// 3
object GetFirstPC();
// 4
object GetObjectByTag(string sTag, int nNth = 0);
// 5
void ActionUseObject(object oPlaceable);
// 6
void ActionInteractObject(object oPlaceable);
// 7
object GetLastOpenedBy();
// 8
void ActionOpenDoor(object oDoor);
// 9
void ActionLockObject(object oTarget);
// 10
void SetLocked(object oTarget, int bLocked);
// 11
int GetLocked(object oTarget);
"#;

/// Spawn scripts that use the object tagged so (by routine), the panel's
/// `OnUsed`, which tells the player its user's tag, the gate's `OnOpen`,
/// which tells its opener's, and heartbeats that open and lock their own
/// door, or lock and unlock it, telling the player each lock it reads back
/// as set (`READ_BACK`).
fn npc_library() -> crate::script::Library {
    use fmt_odyssey::ncs::{Const, Op};
    let uses = |routine: u16, tag: &str| {
        let mut asm = script_ncs::probes::Asm::default();
        asm.op(Op::Const(Const::Int(0)))
            .op(Op::Const(Const::String(tag.as_bytes().to_vec())))
            .op(Op::Action {
                routine: 4,
                args: 2,
            })
            .op(Op::Action { routine, args: 1 })
            .op(Op::Retn);
        asm.build()
    };
    let tells = |last: u16| {
        let mut asm = script_ncs::probes::Asm::default();
        asm.op(Op::Action {
            routine: last,
            args: 0,
        })
        .op(Op::Action {
            routine: 2,
            args: 1,
        })
        .op(Op::Action {
            routine: 3,
            args: 0,
        })
        .op(Op::Action {
            routine: 0,
            args: 2,
        })
        .op(Op::Retn);
        asm.build()
    };
    let on_itself = |routine: u16| {
        let mut asm = script_ncs::probes::Asm::default();
        asm.op(Op::Const(Const::Object(0)))
            .op(Op::Action { routine, args: 1 })
            .op(Op::Retn);
        asm.build()
    };
    // `SetLocked(OBJECT_SELF, v); if (GetLocked(OBJECT_SELF) == v)
    // SendMessageToPC(GetFirstPC(), word)`, for each of `READ_BACK`.
    let mut flips = script_ncs::probes::Asm::default();
    for (locked, word, skip) in READ_BACK {
        let jump: fn(i32) -> Op = if locked { Op::Jz } else { Op::Jnz };
        flips
            .op(Op::Const(Const::Int(i32::from(locked))))
            .op(Op::Const(Const::Object(0)))
            .op(Op::Action {
                routine: 10,
                args: 2,
            })
            .op(Op::Const(Const::Object(0)))
            .op(Op::Action {
                routine: 11,
                args: 1,
            })
            .to(jump, skip)
            .op(Op::Const(Const::String(word.as_bytes().to_vec())))
            .op(Op::Action {
                routine: 3,
                args: 0,
            })
            .op(Op::Action {
                routine: 0,
                args: 2,
            })
            .label(skip);
    }
    flips.op(Op::Retn);
    // `SetLocked(OBJECT_SELF, TRUE)`.
    let mut sets_lock = script_ncs::probes::Asm::default();
    sets_lock
        .op(Op::Const(Const::Int(1)))
        .op(Op::Const(Const::Object(0)))
        .op(Op::Action {
            routine: 10,
            args: 2,
        })
        .op(Op::Retn);
    let sets_lock = sets_lock.build();
    crate::probe::library(
        NPC_CATALOG,
        [
            ("probe_worker", uses(5, "panel")),
            ("probe_doorman", uses(6, "gate")),
            ("probe_used_by", tells(1)),
            ("probe_opened_by", tells(7)),
            ("probe_opens_itself", on_itself(8)),
            ("probe_locks_itself", on_itself(9)),
            ("probe_flips_its_lock", flips.build()),
            ("probe_sets_its_lock", sets_lock.clone()),
            ("probe_also_sets_its_lock", sets_lock),
        ],
    )
}

/// What `probe_flips_its_lock` sets its lock to in turn, the word it tells
/// when it reads that back, and its jump's label past the telling.
const READ_BACK: [(bool, &str, &str); 2] = [(true, "locked", "set"), (false, "unlocked", "unset")];

/// How long the NPC probe runs at most (8 ms steps).
const NPC_STEPS: usize = 500;
/// How long the self-opening gate's run lasts (8 ms steps): past its
/// first heartbeat.
const SELF_OPEN_STEPS: usize = 1000;

/// The NPC probe's run: each step's gate state, what the panel and the
/// gate told the player and at which step, the last snapshot.
type NpcRan = (Vec<u8>, Vec<(usize, String)>, crate::Snapshot);

fn npc_scenario() -> Result<NpcRan, String> {
    ground_scenario(&[("OnOpen", "probe_opened_by")], None, true, NPC_STEPS)
}

/// The proving ground with its gate's `scripts` (and, given, whether its
/// lock may be locked again), the NPCs (`npcs`: the worker and the
/// doorman) or none, run for `steps`.
fn ground_scenario(
    scripts: &[(&str, &str)],
    lock: Option<(bool, bool)>,
    npcs: bool,
    steps: usize,
) -> Result<NpcRan, String> {
    spared_ground_scenario(&[], scripts, lock, npcs, steps)
}

/// `ground_scenario` with the scripts whose `SetLocked` never locks the
/// gate (`ObjectData::spared_locks`).
fn spared_ground_scenario(
    spared: &[&str],
    scripts: &[(&str, &str)],
    lock: Option<(bool, bool)>,
    npcs: bool,
    steps: usize,
) -> Result<NpcRan, String> {
    use crate::module::{ObjectData, Placement};
    use crate::notice::Notice;
    use crate::{StepReason, TickInput, WorldConfig};

    let ground = crate::determinism::proving_ground();
    let mut data = (**ground.module().ok_or("the ground has no module")?).clone();
    let Some(Placement::Own(gate)) = data.placements.first_mut() else {
        return Err("the ground's first object is not its door".into());
    };
    gate.spared_locks = spared.iter().map(|script| (*script).to_string()).collect();
    gate.scripts = scripts
        .iter()
        .map(|(hook, script)| ((*hook).into(), (*script).into()))
        .collect();
    if let Some((lockable, key_required)) = lock {
        gate.lock = Some(crate::module::Lock {
            lockable,
            key_required,
            ..gate
                .lock
                .clone()
                .unwrap_or_else(crate::module::Lock::default)
        });
    }
    let thing = |kind, tag: &str, at, hook: &str, script: &str| ObjectData {
        kind,
        tag: tag.into(),
        useable: true,
        scripts: vec![(hook.into(), script.into())],
        ..ObjectData::unknown(tag, floor_at(at), 0.0)
    };
    let others = [
        thing(
            ObjectKind::Placeable,
            "panel",
            [-4.5, 3.0],
            "OnUsed",
            "probe_used_by",
        ),
        thing(
            ObjectKind::Creature,
            "worker",
            [-2.0, 4.5],
            "ScriptSpawn",
            "probe_worker",
        ),
        // Out of the door's reach. Its box is square to the world, not
        // the turned ground, so at v = -3.0 it would stand in the ramp.
        thing(
            ObjectKind::Creature,
            "doorman",
            [-3.5, -2.0],
            "ScriptSpawn",
            "probe_doorman",
        ),
    ];
    if npcs {
        data.placements.extend(others.map(Placement::Own));
    }
    // The floor as a navigation mesh, for the creatures' walks (the ground
    // has none of its own).
    let floor = [[-7.5, -5.5], [7.5, -5.5], [7.5, 5.5], [-7.5, 5.5]].map(floor_at);
    let nav = collision::nav::NavMesh::build(
        &[
            [floor[0], floor[1], floor[2]],
            [floor[0], floor[2], floor[3]],
        ],
        crate::walk::CLEARANCE * collision::UNIT,
    );
    let level = ground
        .with_module(data)
        .with_scripts(npc_library())
        .with_nav(nav);
    let mut world = super::super::SimWorld::new(
        WorldConfig {
            seed: 1,
            seats: 1,
            wanderers: 0,
            spawn: [0.0; 3],
            yaw: 0.0,
            sheet: crate::combat::Sheet::dev_soldier(),
            guests: crate::Guests::Avatars,
        },
        level,
    )
    .map_err(|error| error.to_string())?;
    let mut gates = Vec::new();
    let mut told = Vec::new();
    let mut last = None;
    for step in 0..steps {
        let snapshot = crate::step(
            &mut world,
            step as u64 + 1,
            &TickInput::default(),
            8,
            StepReason::Authority,
        );
        gates.push(
            snapshot
                .entities
                .iter()
                .find(|entity| matches!(entity.kind, crate::Kind::Object(_, GATE)))
                .and_then(|entity| entity.object)
                .map_or(u8::MAX, |object| object.state),
        );
        for (_, notice) in world.take_notices() {
            if let Notice::Said(words) = notice {
                told.push((step, words));
            }
        }
        last = Some(snapshot);
    }
    Ok((gates, told, last.ok_or("no steps")?))
}

/// Whether the gate ends locked. It is None when there is no gate.
fn gate_locked(last: &crate::Snapshot) -> Option<bool> {
    last.entities
        .iter()
        .find(|entity| matches!(entity.kind, crate::Kind::Object(_, GATE)))
        .and_then(|entity| entity.object)
        .map(|object| object.lock == crate::snapshot::lock::LOCKED)
}

/// The made-placeable probe's catalog.
const MAKE_CATALOG: &str = r#"
int OBJECT_TYPE_CREATURE = 1;
int OBJECT_TYPE_PLACEABLE = 64;
// 0
vector Vector(float x=0.0f, float y=0.0f, float z=0.0f);
// 1
location Location(vector vPosition, float fOrientation);
// 2
object CreateObject(int nObjectType, string sTemplate, location lLocation, int bUseAppearAnimation=FALSE);
"#;

/// How far ahead of the entry the made box's middle stands (metres, along
/// the world's x), and its half width.
const BOX_AHEAD: f32 = 1.5;
const BOX_HALF: f32 = 0.4;

/// The player walks from the entry along the world's x while a creature's
/// spawn script makes a placeable (`CreateObject`) square in its way, a
/// box of the template's walkmesh size, its template placing it dead
/// (`AnimationState` 3): how far the player got (metres from the entry),
/// the last snapshot.
fn made_scenario() -> Result<(f32, crate::Snapshot), String> {
    use crate::module::{ObjectData, Placement};
    use crate::{Command, Seat, StepReason, TickInput, WorldConfig};
    use fmt_odyssey::ncs::{Const, Op};

    let ground = crate::determinism::proving_ground();
    let mut data = (**ground.module().ok_or("the ground has no module")?).clone();
    data.placements.push(Placement::Own(ObjectData {
        kind: ObjectKind::Creature,
        tag: "maker".into(),
        scripts: vec![("ScriptSpawn".into(), "probe_make".into())],
        ..ObjectData::unknown("maker", floor_at([-6.0, 4.5]), 0.0)
    }));
    let entry = floor_at([-4.0, 0.0]);
    let at = [entry[0] + BOX_AHEAD, entry[1], entry[2]];
    let mut make = script_ncs::probes::Asm::default();
    make.op(Op::Const(Const::Int(0)))
        .op(Op::Const(Const::Float(0.0)))
        .op(Op::Const(Const::Float(at[2])))
        .op(Op::Const(Const::Float(at[1])))
        .op(Op::Const(Const::Float(at[0])))
        .op(Op::Action {
            routine: 0,
            args: 3,
        })
        .op(Op::Action {
            routine: 1,
            args: 2,
        })
        .op(Op::Const(Const::String(b"probe_box".to_vec())))
        .op(Op::Const(Const::Int(64)))
        .op(Op::Action {
            routine: 2,
            args: 4,
        })
        .op(Op::Retn);
    let template = ObjectData {
        kind: ObjectKind::Placeable,
        geometry: vec![[-BOX_HALF, -BOX_HALF, 0.0], [BOX_HALF, BOX_HALF, 1.0]],
        state: crate::snapshot::look::DEAD,
        ..ObjectData::unknown("probe_box", [0.0; 3], 0.0)
    };
    let library = crate::probe::library(MAKE_CATALOG, [("probe_make", make.build())])
        .with_placeables([("probe_box".to_string(), std::sync::Arc::new(template))].into());
    let level = ground.with_module(data).with_scripts(library);
    let mut world = super::super::SimWorld::new(
        WorldConfig {
            seed: 1,
            seats: 1,
            wanderers: 0,
            spawn: [0.0; 3],
            yaw: 0.0,
            sheet: crate::combat::Sheet::dev_soldier(),
            guests: crate::Guests::Avatars,
        },
        level,
    )
    .map_err(|error| error.to_string())?;
    // Its view turned to the world's x (a command's angles add to its
    // delta angles).
    let delta = world
        .snapshot()
        .entities
        .iter()
        .find_map(|entity| {
            entity
                .player
                .filter(|_| matches!(entity.kind, crate::Kind::Avatar(_)))
        })
        .ok_or("no player")?
        .view_offset;
    let mut input = TickInput::default();
    input.insert(
        Seat(0),
        Command {
            angles: [0, 0i16.wrapping_sub(delta[1]), 0],
            forward: 127,
            ..Command::default()
        },
    );
    let mut last = None;
    for step in 0..MADE_STEPS {
        last = Some(crate::step(
            &mut world,
            step as u64 + 1,
            &input,
            8,
            StepReason::Authority,
        ));
    }
    let last = last.ok_or("no steps")?;
    let player = last
        .entities
        .iter()
        .find(|entity| matches!(entity.kind, crate::Kind::Avatar(_)))
        .ok_or("no player")?;
    Ok((player.position[0] - entry[0], last))
}

/// How long the made-placeable probe walks (8 ms steps): 2 s, past the box
/// were it not there.
const MADE_STEPS: usize = 250;

/// The lasting-visual probe's catalog.
const GLOW_CATALOG: &str = r#"
int DURATION_TYPE_TEMPORARY = 1;
// 0
effect EffectVisualEffect(int nVisualEffectId, int nMissEffect=FALSE);
// 1
void ApplyEffectToObject(int nDurationType, effect eEffect, object oTarget, float fDuration=0.0f);
// 2
void ClearAllEffects();
"#;

/// The row the lasting-visual probe puts on (an energy shield's).
const GLOW_ROW: u16 = 2040;

/// A creature's spawn script puts a visual on itself for a minute, its
/// heartbeat clears its effects: the visuals' rows running after the spawn
/// and after the first heartbeat of the regular period (`Effects::visuals`).
fn kept_visual_scenario() -> Result<(Vec<u16>, Vec<u16>), String> {
    use crate::module::{ObjectData, Placement};
    use crate::{StepReason, TickInput, WorldConfig};
    use fmt_odyssey::ncs::{Const, Op};

    let ground = crate::determinism::proving_ground();
    let mut data = (**ground.module().ok_or("the ground has no module")?).clone();
    data.placements.push(Placement::Own(ObjectData {
        kind: ObjectKind::Creature,
        tag: "glower".into(),
        scripts: vec![
            ("ScriptSpawn".into(), "probe_glow".into()),
            ("ScriptHeartbeat".into(), "probe_clear".into()),
        ],
        ..ObjectData::unknown("glower", floor_at([-6.0, 4.5]), 0.0)
    }));
    let mut glow = script_ncs::probes::Asm::default();
    glow.op(Op::Const(Const::Float(60.0)))
        .op(Op::Const(Const::Object(0)))
        .op(Op::Const(Const::Int(0)))
        .op(Op::Const(Const::Int(i32::from(GLOW_ROW))))
        .op(Op::Action {
            routine: 0,
            args: 2,
        })
        .op(Op::Const(Const::Int(1)))
        .op(Op::Action {
            routine: 1,
            args: 4,
        })
        .op(Op::Retn);
    let mut clear = script_ncs::probes::Asm::default();
    clear
        .op(Op::Action {
            routine: 2,
            args: 0,
        })
        .op(Op::Retn);
    let library = crate::probe::library(
        GLOW_CATALOG,
        [("probe_glow", glow.build()), ("probe_clear", clear.build())],
    );
    let level = ground.with_module(data).with_scripts(library);
    let mut world = super::super::SimWorld::new(WorldConfig::one_seat(), level)
        .map_err(|error| error.to_string())?;
    // The heartbeat that runs right behind the spawn script would clear the
    // visual before it is seen. This is about a later one.
    let mut state = world.script_state().clone();
    state.pending.retain(|event| event.script != "probe_clear");
    world.set_script_state(state);
    let input = TickInput::default();
    let mut rows = |steps: std::ops::Range<u64>| -> Result<Vec<u16>, String> {
        let mut last = None;
        for step in steps {
            last = Some(crate::step(
                &mut world,
                step,
                &input,
                8,
                StepReason::Authority,
            ));
        }
        let last = last.ok_or("no steps")?;
        Ok(last
            .entities
            .iter()
            .filter_map(|entity| entity.fighter.as_ref())
            .flat_map(|fighter| fighter.effects.visuals(last.time_ms).map(|(row, ..)| row))
            .collect())
    };
    let spawned = rows(1..20)?;
    // Past the first heartbeat (every 6 s, at its own moment).
    let cleared = rows(20..900)?;
    Ok((spawned, cleared))
}

/// The linked-hold probe's catalog.
const HOLD_CATALOG: &str = r#"
int DURATION_TYPE_TEMPORARY = 1;
int DURATION_TYPE_PERMANENT = 2;
// 0
effect EffectVisualEffect(int nVisualEffectId, int nMissEffect=FALSE);
// 1
void ApplyEffectToObject(int nDurationType, effect eEffect, object oTarget, float fDuration=0.0f);
// 2
effect EffectParalyze();
// 3
effect EffectLinkEffects(effect eChildEffect, effect eParentEffect);
"#;

/// The rows the linked-hold probe's three links show: the first taken for
/// the script's 12 s, the second kept off by the first's hold, the third
/// permanent on another creature.
const HOLD_ROWS: [u16; 3] = [2040, 2041, 2042];

/// A creature's spawn script links paralysis to a visual twice, for 12 s;
/// another's links them for good: the visuals running after the spawns and
/// after C11's hold has ended (`Effects::visuals`).
fn linked_hold_scenario() -> Result<(Vec<u16>, Vec<u16>), String> {
    use crate::module::{ObjectData, Placement};
    use crate::{StepReason, TickInput, WorldConfig};
    use fmt_odyssey::ncs::{Const, Op};

    let link = |asm: &mut script_ncs::probes::Asm, row: u16, kind: i32, seconds: f32| {
        asm.op(Op::Const(Const::Float(seconds)))
            .op(Op::Const(Const::Object(0)))
            .op(Op::Const(Const::Int(0)))
            .op(Op::Const(Const::Int(i32::from(row))))
            .op(Op::Action {
                routine: 0,
                args: 2,
            })
            .op(Op::Action {
                routine: 2,
                args: 0,
            })
            .op(Op::Action {
                routine: 3,
                args: 2,
            })
            .op(Op::Const(Const::Int(kind)))
            .op(Op::Action {
                routine: 1,
                args: 4,
            });
    };
    let mut twice = script_ncs::probes::Asm::default();
    link(&mut twice, HOLD_ROWS[0], 1, 12.0);
    link(&mut twice, HOLD_ROWS[1], 1, 12.0);
    twice.op(Op::Retn);
    let mut for_good = script_ncs::probes::Asm::default();
    link(&mut for_good, HOLD_ROWS[2], 2, 0.0);
    for_good.op(Op::Retn);

    let ground = crate::determinism::proving_ground();
    let mut data = (**ground.module().ok_or("the ground has no module")?).clone();
    for (tag, script, x) in [
        ("held", "probe_twice", -6.0),
        ("captive", "probe_for_good", -4.0),
    ] {
        data.placements.push(Placement::Own(ObjectData {
            kind: ObjectKind::Creature,
            tag: tag.into(),
            scripts: vec![("ScriptSpawn".into(), script.into())],
            ..ObjectData::unknown(tag, floor_at([x, 4.5]), 0.0)
        }));
    }
    let library = crate::probe::library(
        HOLD_CATALOG,
        [
            ("probe_twice", twice.build()),
            ("probe_for_good", for_good.build()),
        ],
    );
    let level = ground.with_module(data).with_scripts(library);
    let mut world = super::super::SimWorld::new(WorldConfig::one_seat(), level)
        .map_err(|error| error.to_string())?;
    let input = TickInput::default();
    let mut rows = |steps: std::ops::Range<u64>| -> Result<Vec<u16>, String> {
        let mut last = None;
        for step in steps {
            last = Some(crate::step(
                &mut world,
                step,
                &input,
                8,
                StepReason::Authority,
            ));
        }
        let last = last.ok_or("no steps")?;
        let mut rows: Vec<u16> = last
            .entities
            .iter()
            .filter_map(|entity| entity.fighter.as_ref())
            .flat_map(|fighter| fighter.effects.visuals(last.time_ms).map(|(row, ..)| row))
            .collect();
        rows.sort_unstable();
        Ok(rows)
    };
    let spawned = rows(1..20)?;
    let steps = crate::combat::force::ja::STUN_MS / 8 + 20;
    let ended = rows(20..20 + steps)?;
    Ok((spawned, ended))
}

/// The held-use probe's phases (8 ms steps): use held 320 ms (three of
/// JA's 100 ms repeats), let go, held again, let go, then held with a click
/// on the same panel in its first step.
const HELD: [(usize, bool, bool); 5] = [
    (40, true, false),
    (5, false, false),
    (5, true, false),
    (5, false, false),
    (5, true, true),
];

/// The player, facing a panel a metre off, presses use by `HELD`'s
/// phases: how many times the panel's `OnUsed` ran by the end of each.
fn held_scenario() -> Result<Vec<usize>, String> {
    use crate::module::{ObjectData, Placement};
    use crate::notice::Notice;
    use crate::{Command, StepReason, TickInput, WorldConfig};

    const PANEL_AT: u32 = 2;
    let ground = crate::determinism::proving_ground();
    let mut data = (**ground.module().ok_or("the ground has no module")?).clone();
    let panel = floor_at([-2.2, 0.0]);
    data.placements.push(Placement::Own(ObjectData {
        kind: ObjectKind::Placeable,
        tag: "panel".into(),
        useable: true,
        scripts: vec![("OnUsed".into(), "probe_used".into())],
        ..ObjectData::unknown("panel", panel, 0.0)
    }));
    let level = ground.with_module(data).with_scripts(library());
    let mut world = super::super::SimWorld::new(WorldConfig::one_seat(), level)
        .map_err(|error| error.to_string())?;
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
    let (pitch, yaw) = crate::combat::mind::aim(eye, [panel[0], panel[1], panel[2] + 0.5]);
    let (mut step, mut used, mut counts) = (0u64, 0, Vec::new());
    for (steps, held, click) in HELD {
        for nth in 0..steps {
            let mut input = TickInput::default();
            input.insert(
                Seat(0),
                Command {
                    angles: crate::moves::view_angles(pitch, yaw),
                    buttons: if held { crate::buttons::USE } else { 0 },
                    ..Command::default()
                },
            );
            if click && nth == 0 {
                input.act(
                    Seat(0),
                    Action::Use {
                        object: PANEL_AT,
                        verb: Verb::Use,
                    },
                );
            }
            step += 1;
            crate::step(&mut world, step, &input, 8, StepReason::Authority);
            used += world
                .take_notices()
                .iter()
                .filter(|(_, notice)| *notice == Notice::Said("used".into()))
                .count();
        }
        counts.push(used);
    }
    Ok(counts)
}

/// Where the key-use probe looks from `NEAR`: the door's middle, the panel
/// beside it (inside the use's cone past the door), and away along the wall.
#[derive(Clone, Copy)]
enum Aim {
    Door,
    Panel,
    Away,
}

/// The key-use probe's panel, beside the ground's door (`GATE`).
const BESIDE_DOOR: [f32; 2] = [-0.6, 0.6];

/// The player at `NEAR`, a panel with a use script beside the door, looks
/// by `aim`: what `SimWorld::key_use` says its use key would act on, then,
/// pressed once, whether the door opened and how often the panel's
/// `OnUsed` ran.
fn key_use_scenario(aim: Aim) -> Result<(Option<super::super::KeyUse>, bool, usize), String> {
    use crate::module::{ObjectData, Placement};
    use crate::notice::Notice;
    use crate::{Command, StepReason, TickInput, WorldConfig};

    let ground = crate::determinism::proving_ground();
    let mut data = (**ground.module().ok_or("the ground has no module")?).clone();
    let panel = floor_at(BESIDE_DOOR);
    data.placements.push(Placement::Own(ObjectData {
        kind: ObjectKind::Placeable,
        tag: "panel".into(),
        useable: true,
        scripts: vec![("OnUsed".into(), "probe_used".into())],
        ..ObjectData::unknown("panel", panel, 0.0)
    }));
    let level = ground.with_module(data).with_scripts(library());
    let mut world = super::super::SimWorld::new(WorldConfig::one_seat(), level)
        .map_err(|error| error.to_string())?;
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
    let looked = match aim {
        Aim::Door => {
            let door = floor_at([0.0, 0.0]);
            [door[0], door[1], door[2] + 1.0]
        }
        Aim::Panel => [panel[0], panel[1], panel[2] + 0.5],
        Aim::Away => {
            let along = floor_at([NEAR[0], -3.0]);
            [along[0], along[1], eye[2]]
        }
    };
    let (pitch, yaw) = crate::combat::mind::aim(eye, looked);
    let angles = crate::moves::view_angles(pitch, yaw);
    let said = world.key_use(Seat(0), angles);
    // One step's press, then let go while its scripts run.
    let (mut last, mut used) = (None, 0);
    for step in 1..=5 {
        let mut input = TickInput::default();
        input.insert(
            Seat(0),
            Command {
                angles,
                buttons: if step == 1 { crate::buttons::USE } else { 0 },
                ..Command::default()
            },
        );
        last = Some(crate::step(
            &mut world,
            step,
            &input,
            8,
            StepReason::Authority,
        ));
        used += world
            .take_notices()
            .iter()
            .filter(|(_, notice)| *notice == Notice::Said("used".into()))
            .count();
    }
    let opened = last
        .ok_or("no steps")?
        .entities
        .iter()
        .find(|entity| entity.kind == crate::Kind::Object(ObjectKind::Door, GATE))
        .and_then(|entity| entity.object)
        .is_some_and(|object| object.state != 0);
    Ok((said, opened, used))
}

/// The power-check probe's routines.
const SPELL_CATALOG: &str = r#"
// 0
void SendMessageToPC(object oPlayer, string szMessage);
// 1
object GetFirstPC();
// 2
int GetHasSpell(int nSpell, object oCreature=OBJECT_SELF);
// 3
string IntToString(int nInteger);
"#;

/// The power-check probe's power (a `spells.2da` row) and its cost.
const SPELL_ROW: u16 = 5;
const SPELL_COST: u16 = 10;

/// A creature that knows `SPELL_ROW` if `knows`, with `fp` FP, asks
/// `GetHasSpell` of it in its spawn script: what it said ("1" or "0").
fn has_spell_scenario(knows: bool, fp: u16) -> Result<Vec<String>, String> {
    use crate::combat::Sheet;
    use crate::module::{ObjectData, Placement};
    use crate::notice::Notice;
    use crate::{StepReason, TickInput, WorldConfig};
    use fmt_odyssey::ncs::{Const, Op};

    let ground = crate::determinism::proving_ground();
    let mut data = (**ground.module().ok_or("the ground has no module")?).clone();
    data.force_costs = vec![0; usize::from(SPELL_ROW) + 1];
    data.force_costs[usize::from(SPELL_ROW)] = SPELL_COST;
    let mut sheet = Sheet::dev_soldier();
    sheet.max_fp = fp;
    if knows {
        sheet.powers.insert(SPELL_ROW);
    }
    data.placements.push(Placement::Own(ObjectData {
        kind: ObjectKind::Creature,
        tag: "caster".into(),
        sheet: Some(sheet),
        scripts: vec![("ScriptSpawn".into(), "probe_has_spell".into())],
        ..ObjectData::unknown("caster", floor_at([-3.0, 3.0]), 0.0)
    }));
    let mut asks = script_ncs::probes::Asm::default();
    asks.op(Op::Const(Const::Object(0)))
        .op(Op::Const(Const::Int(i32::from(SPELL_ROW))))
        .op(Op::Action {
            routine: 2,
            args: 2,
        })
        .op(Op::Action {
            routine: 3,
            args: 1,
        })
        .op(Op::Action {
            routine: 1,
            args: 0,
        })
        .op(Op::Action {
            routine: 0,
            args: 2,
        })
        .op(Op::Retn);
    let library = crate::probe::library(SPELL_CATALOG, [("probe_has_spell", asks.build())]);
    let level = ground.with_module(data).with_scripts(library);
    let mut world = super::super::SimWorld::new(WorldConfig::one_seat(), level)
        .map_err(|error| error.to_string())?;
    let mut said = Vec::new();
    for step in 1..=20 {
        crate::step(
            &mut world,
            step,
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
    Ok(said)
}

/// The hearing probe's routines.
const HEARING_CATALOG: &str = r#"
// 0
void SendMessageToPC(object oPlayer, string szMessage);
// 1
object GetFirstPC();
// 2
void SpeakString(string sStringToSpeak, int nTalkVolume = TALKVOLUME_TALK);
// 3
void SetListening(object oObject, int bValue);
// 4
void SetListenPattern(object oObject, string sPattern, int nNumber = 0);
// 5
string GetTag(object oObject);
"#;

/// The hearing probe's listeners' hearing (metres, `ranges.2da`'s default
/// `secondaryrange`) and where they stand from the shouter: the far one off
/// the ground, past the 20 m the area's loader looks for a floor for it
/// (`install::settle`), so it stays there.
const HEARING_M: f32 = 20.0;
const LISTENERS: [(&str, f32); 2] = [("near", 5.0), ("far", 45.0)];

/// A creature silent-shouts (`TALKVOLUME_SILENT_SHOUT`) on its heartbeat;
/// two listening for it, of 20 m hearing, stand 5 m and 45 m off: the tags
/// of those who heard it.
fn hearing_scenario() -> Result<Vec<String>, String> {
    use crate::module::{ObjectData, Placement, Senses};
    use crate::notice::Notice;
    use crate::{StepReason, TickInput, WorldConfig};
    use fmt_odyssey::ncs::{Const, Op};

    const PATTERN: &[u8] = b"help";
    let ground = crate::determinism::proving_ground();
    let mut data = (**ground.module().ok_or("the ground has no module")?).clone();
    let creature = |tag: &str, at: [f32; 2], scripts: Vec<(String, String)>| ObjectData {
        kind: ObjectKind::Creature,
        tag: tag.into(),
        senses: Some(Senses {
            sight: HEARING_M,
            hearing: HEARING_M,
        }),
        scripts,
        ..ObjectData::unknown(tag, floor_at(at), 0.0)
    };
    data.placements.push(Placement::Own(creature(
        "shouter",
        [-6.0, -4.0],
        vec![("ScriptHeartbeat".into(), "probe_shout".into())],
    )));
    for (tag, off) in LISTENERS {
        data.placements.push(Placement::Own(creature(
            tag,
            [-6.0 + off, -4.0],
            vec![
                ("ScriptSpawn".into(), "probe_listen".into()),
                ("ScriptDialogue".into(), "probe_heard".into()),
            ],
        )));
    }
    let mut shout = script_ncs::probes::Asm::default();
    shout
        .op(Op::Const(Const::Int(4)))
        .op(Op::Const(Const::String(PATTERN.to_vec())))
        .op(Op::Action {
            routine: 2,
            args: 2,
        })
        .op(Op::Retn);
    let mut listen = script_ncs::probes::Asm::default();
    listen
        .op(Op::Const(Const::Int(1)))
        .op(Op::Const(Const::Object(0)))
        .op(Op::Action {
            routine: 3,
            args: 2,
        })
        .op(Op::Const(Const::Int(1)))
        .op(Op::Const(Const::String(PATTERN.to_vec())))
        .op(Op::Const(Const::Object(0)))
        .op(Op::Action {
            routine: 4,
            args: 3,
        })
        .op(Op::Retn);
    let mut heard = script_ncs::probes::Asm::default();
    heard
        .op(Op::Const(Const::Object(0)))
        .op(Op::Action {
            routine: 5,
            args: 1,
        })
        .op(Op::Action {
            routine: 1,
            args: 0,
        })
        .op(Op::Action {
            routine: 0,
            args: 2,
        })
        .op(Op::Retn);
    let library = crate::probe::library(
        HEARING_CATALOG,
        [
            ("probe_shout", shout.build()),
            ("probe_listen", listen.build()),
            ("probe_heard", heard.build()),
        ],
    );
    let level = ground.with_module(data).with_scripts(library);
    let mut world = super::super::SimWorld::new(WorldConfig::one_seat(), level)
        .map_err(|error| error.to_string())?;
    let mut tags = Vec::new();
    // Past the first heartbeat (every 6 s, at its own moment).
    for step in 1..=900 {
        crate::step(
            &mut world,
            step,
            &TickInput::default(),
            8,
            StepReason::Authority,
        );
        tags.extend(
            world
                .take_notices()
                .into_iter()
                .filter_map(|(_, notice)| match notice {
                    Notice::Said(words) => Some(words),
                    _ => None,
                }),
        );
    }
    tags.sort();
    tags.dedup();
    Ok(tags)
}

/// The airborne-move probe's routines.
const MOVE_CATALOG: &str = r#"
// 0
object GetObjectByTag(string sTag, int nNth = 0);
// 1
void ActionMoveToObject(object oMoveTo, int bRun=FALSE, float fRange=1.0f);
"#;

/// How long the airborne-move probe runs (8 ms steps): 4 s.
const AIRBORNE_STEPS: usize = 500;

/// A creature whose spawn script runs it to a post 3 m off
/// (`ActionMoveToObject`) starts 4 m up in the air (thrown, as a blow
/// throws Malak off the Star Forge's ledge): how far from the post it ends
/// (metres).
fn airborne_scenario() -> Result<f32, String> {
    use crate::module::{ObjectData, Placement};
    use crate::{StepReason, TickInput, WorldConfig};
    use fmt_odyssey::ncs::{Const, Op};

    const MOVER: u32 = 2;
    let ground = crate::determinism::proving_ground();
    let mut data = (**ground.module().ok_or("the ground has no module")?).clone();
    let post = floor_at([-6.0, 3.0]);
    data.placements.extend(
        [
            ObjectData {
                kind: ObjectKind::Creature,
                tag: "mover".into(),
                scripts: vec![("ScriptSpawn".into(), "probe_mover".into())],
                ..ObjectData::unknown("mover", floor_at([-3.0, 3.0]), 0.0)
            },
            ObjectData {
                kind: ObjectKind::Placeable,
                tag: "post".into(),
                ..ObjectData::unknown("post", post, 0.0)
            },
        ]
        .map(Placement::Own),
    );
    let mut mover = script_ncs::probes::Asm::default();
    mover
        .op(Op::Const(Const::Float(1.0)))
        .op(Op::Const(Const::Int(1)))
        .op(Op::Const(Const::Int(0)))
        .op(Op::Const(Const::String(b"post".to_vec())))
        .op(Op::Action {
            routine: 0,
            args: 2,
        })
        .op(Op::Action {
            routine: 1,
            args: 3,
        })
        .op(Op::Retn);
    let floor = [[-7.5, -5.5], [7.5, -5.5], [7.5, 5.5], [-7.5, 5.5]].map(floor_at);
    let nav = collision::nav::NavMesh::build(
        &[
            [floor[0], floor[1], floor[2]],
            [floor[0], floor[2], floor[3]],
        ],
        crate::walk::CLEARANCE * collision::UNIT,
    );
    let library = crate::probe::library(MOVE_CATALOG, [("probe_mover", mover.build())]);
    let level = ground.with_module(data).with_scripts(library).with_nav(nav);
    let mut world = super::super::SimWorld::new(WorldConfig::one_seat(), level)
        .map_err(|error| error.to_string())?;
    let mut bodies = world
        .world
        .query::<(&super::super::Object, &mut super::super::Player)>();
    for (object, mut player) in bodies.iter_mut(&mut world.world) {
        if object.index == MOVER {
            player.0.origin[2] += 4.0 / collision::UNIT;
            player.0.ground = None;
        }
    }
    let mut last = None;
    for step in 0..AIRBORNE_STEPS {
        last = Some(crate::step(
            &mut world,
            step as u64 + 1,
            &TickInput::default(),
            8,
            StepReason::Authority,
        ));
    }
    let last = last.ok_or("no steps")?;
    let at = last
        .entities
        .iter()
        .find(|entity| matches!(entity.kind, crate::Kind::Object(_, MOVER)))
        .ok_or("no mover")?
        .position;
    Ok((at[0] - post[0]).hypot(at[1] - post[1]))
}

/// The NPC checks: a creature's spawn script `ActionUseObject`s a panel
/// out of its reach, it walks there and the panel's `OnUsed` sees it as
/// its user; another's `ActionInteractObject` on the door, shut and out of
/// its reach, walks there and opens it, and the door's `OnOpen` runs once
/// with it as the opener; a placeable a spawn script makes stops the
/// player walking into it; a held use acts once, as KOTOR's click (again
/// only once let go; a click with it the same use); a scripted move given
/// in the air is judged once its mover lands, and taken; two runs end the
/// same. For the approved test
/// `use_scripts`.
pub fn script_probes() -> Vec<(&'static str, Result<String, String>)> {
    let check = |ok: bool, what: String| if ok { Ok(what) } else { Err(what) };
    let (gates, told, last) = match npc_scenario() {
        Ok(ran) => ran,
        Err(why) => return vec![("npc_scenario", Err(why))],
    };
    let made = made_scenario();
    let kept = kept_visual_scenario();
    let linked_hold = linked_hold_scenario();
    let held = held_scenario();
    let keyed: Result<Vec<_>, String> = [Aim::Door, Aim::Panel, Aim::Away]
        .into_iter()
        .map(key_use_scenario)
        .collect();
    let airborne = airborne_scenario();
    let has_spell: Result<Vec<_>, String> = [(true, SPELL_COST), (true, 1), (false, SPELL_COST)]
        .into_iter()
        .map(|(knows, fp)| has_spell_scenario(knows, fp))
        .collect();
    let hearing = hearing_scenario();
    let again = npc_scenario().map(|(_, _, last)| last.hash());
    let itself = ground_scenario(
        &[
            ("OnHeartbeat", "probe_opens_itself"),
            ("OnOpen", "probe_opened_by"),
        ],
        None,
        false,
        SELF_OPEN_STEPS,
    );
    // The gate's lock as (`Lockable`, `KeyRequired`).
    let locked: Result<Vec<_>, String> = [(false, false), (true, false), (true, true)]
        .into_iter()
        .map(|lock| {
            let script = [("OnHeartbeat", "probe_locks_itself")];
            ground_scenario(&script, Some(lock), false, SELF_OPEN_STEPS)
                .map(|(_, _, last)| gate_locked(&last))
        })
        .collect();
    // KOTOR's `SetLocked` sets the flag at once: the same script reads it
    // back (Taris's Sith base cell panels, `tar09_wall1`…`5`).
    let read_back = ground_scenario(
        &[("OnHeartbeat", "probe_flips_its_lock")],
        None,
        false,
        SELF_OPEN_STEPS,
    );
    let spared: Result<Vec<_>, String> = [
        (&["probe_sets_its_lock"][..], "probe_sets_its_lock"),
        (&["probe_sets_its_lock"][..], "probe_also_sets_its_lock"),
        (&[][..], "probe_sets_its_lock"),
    ]
    .into_iter()
    .map(|(spared, script)| {
        let scripts = [("OnHeartbeat", script)];
        spared_ground_scenario(spared, &scripts, None, false, SELF_OPEN_STEPS)
            .map(|(_, _, last)| gate_locked(&last))
    })
    .collect();
    let opened_at = gates.iter().position(|state| *state == 1);
    let told_by = |tag: &str| -> Vec<usize> {
        told.iter()
            .filter(|(_, words)| words == tag)
            .map(|(step, _)| *step)
            .collect()
    };
    let (used, opened) = (told_by("worker"), told_by("doorman"));
    vec![
        (
            "npc_uses_placeable",
            check(used.len() == 1 && used[0] > 10, format!("told {told:?}")),
        ),
        (
            "npc_opens_door",
            check(
                opened_at.is_some_and(|step| step > 10),
                format!("opened at step {opened_at:?}"),
            ),
        ),
        (
            "npc_door_on_open",
            check(
                opened.len() == 1 && opened_at.is_some_and(|step| opened[0] >= step),
                format!("opened at step {opened_at:?}, told {told:?}"),
            ),
        ),
        (
            "door_opening_itself_runs_on_open",
            match itself {
                Ok((gates, told, _)) => check(
                    gates.contains(&1) && told.iter().filter(|(_, by)| by == "gate").count() == 1,
                    format!("the gate open {}, told {told:?}", gates.contains(&1)),
                ),
                Err(why) => Err(why),
            },
        ),
        (
            "lock_action_refused_only_by_a_key",
            match locked {
                Ok(locked) => check(
                    locked == [Some(true), Some(true), Some(false)],
                    format!(
                        "locked after its heartbeat, not lockable, lockable, and lockable with a key required: {locked:?}"
                    ),
                ),
                Err(why) => Err(why),
            },
        ),
        (
            "lock_reads_back_as_set",
            match read_back {
                Ok((_, told, _)) => {
                    let words: Vec<&str> = told.iter().map(|(_, words)| words.as_str()).collect();
                    let want: Vec<&str> = READ_BACK.iter().map(|(_, word, _)| *word).collect();
                    // Each heartbeat tells both, in order.
                    let each =
                        !words.is_empty() && words.chunks(want.len()).all(|beat| beat == want);
                    check(each, format!("told {words:?}"))
                }
                Err(why) => Err(why),
            },
        ),
        (
            "spared_lock_holds_against_its_script",
            match spared {
                Ok(locked) => check(
                    locked == [Some(false), Some(true), Some(true)],
                    format!(
                        "locked: the gate sparing the script, by another script, and the gate sparing none: {locked:?}"
                    ),
                ),
                Err(why) => Err(why),
            },
        ),
        (
            "made_placeable_blocks",
            match &made {
                Ok((along, _)) => check(
                    *along > 0.3 && *along < BOX_AHEAD - BOX_HALF,
                    format!(
                        "the player stopped {along:.2} m on, the box from {:.2}",
                        BOX_AHEAD - BOX_HALF
                    ),
                ),
                Err(why) => Err(why.clone()),
            },
        ),
        (
            "made_placeable_in_its_look",
            match &made {
                Ok((_, last)) => {
                    let looks: Vec<u8> = last
                        .entities
                        .iter()
                        .filter(|entity| {
                            matches!(entity.kind, crate::Kind::Object(ObjectKind::Placeable, _))
                        })
                        .filter_map(|entity| Some(entity.object?.state))
                        .collect();
                    check(
                        looks.contains(&crate::snapshot::look::DEAD),
                        format!("the placeables' looks {looks:?}, the made one's template dead"),
                    )
                }
                Err(why) => Err(why.clone()),
            },
        ),
        (
            "visual_kept_then_cleared",
            match kept {
                Ok((spawned, cleared)) => check(
                    spawned == [GLOW_ROW] && cleared.is_empty(),
                    format!("after the spawn {spawned:?}, after the heartbeat {cleared:?}"),
                ),
                Err(why) => Err(why),
            },
        ),
        (
            "visual_linked_to_a_hold_ends_with_it",
            match linked_hold {
                Ok((spawned, ended)) => check(
                    spawned == [HOLD_ROWS[0], HOLD_ROWS[2]] && ended == [HOLD_ROWS[2]],
                    format!("after the spawns {spawned:?}, after the hold {ended:?}"),
                ),
                Err(why) => Err(why),
            },
        ),
        (
            "held_use_once",
            match held {
                Ok(counts) => check(
                    counts == [1, 1, 2, 2, 3],
                    format!("OnUsed ran by each phase's end: {counts:?}"),
                ),
                Err(why) => Err(why),
            },
        ),
        (
            "key_use_foretold",
            match keyed {
                Ok(ran) => {
                    use super::super::KeyUse;
                    let panel_at = GATE + 2;
                    check(
                        ran == [
                            (Some(KeyUse::Object(GATE)), true, 0),
                            (Some(KeyUse::Object(panel_at)), false, 1),
                            (None, false, 0),
                        ],
                        format!(
                            "(said, door opened, panel used) aimed at door, panel, away: {ran:?}"
                        ),
                    )
                }
                Err(why) => Err(why),
            },
        ),
        (
            "has_spell_paid_for",
            match has_spell {
                Ok(said) => check(
                    said == [vec!["1".to_string()], vec!["0".into()], vec!["0".into()]],
                    format!("known and paid for, known with 1 FP, unknown: {said:?}"),
                ),
                Err(why) => Err(why),
            },
        ),
        (
            "shout_heard_within_hearing",
            match hearing {
                Ok(tags) => check(
                    tags == ["near"],
                    format!("heard a silent shout (5 m and 45 m off, 20 m hearing): {tags:?}"),
                ),
                Err(why) => Err(why),
            },
        ),
        (
            "move_waits_to_land",
            match airborne {
                Ok(off) => check(
                    off <= 1.5,
                    format!("the mover ended {off:.2} m from its post"),
                ),
                Err(why) => Err(why),
            },
        ),
        (
            "same_every_run",
            check(
                again.as_ref().is_ok_and(|hash| *hash == last.hash()),
                format!("{again:?}"),
            ),
        ),
    ]
}

/// How long a walk probe runs at most (8 ms steps).
const WALK_STEPS: usize = 1500;

/// The proving ground with `data` for its module, its floor walkable (the
/// walk's routes), the probe's scripts, and one seat playing `sheet`: the
/// level as the target block sees it, the world.
pub(crate) fn walk_world(
    data: crate::module::ModuleData,
    sheet: crate::combat::Sheet,
) -> Result<(super::super::Level, super::super::SimWorld), String> {
    walk_world_over(data, sheet, &[[-7.5, 7.5]])
}

/// `walk_world` with only the floor between each pair of `strips` (the
/// ground's own x, metres) walkable, each its own island where they do
/// not meet.
fn walk_world_over(
    data: crate::module::ModuleData,
    sheet: crate::combat::Sheet,
    strips: &[[f32; 2]],
) -> Result<(super::super::Level, super::super::SimWorld), String> {
    walk_world_over_with(data, sheet, strips, library())
}

/// `walk_world_over` with the scripts of `scripts`.
fn walk_world_over_with(
    data: crate::module::ModuleData,
    sheet: crate::combat::Sheet,
    strips: &[[f32; 2]],
    scripts: crate::script::Library,
) -> Result<(super::super::Level, super::super::SimWorld), String> {
    let level = crate::determinism::proving_ground()
        .with_module(data)
        .with_scripts(scripts)
        .with_nav(floor_nav(strips));
    let kept = level.clone();
    let world = super::super::SimWorld::new(
        crate::WorldConfig {
            seed: 1,
            seats: 1,
            wanderers: 0,
            spawn: [0.0; 3],
            yaw: 0.0,
            sheet,
            guests: crate::Guests::Avatars,
        },
        level,
    )
    .map_err(|error| error.to_string())?;
    Ok((kept, world))
}

/// A walkmesh over the floor between each pair of `strips` (the ground's
/// own x, metres), each its own island where they do not meet.
pub(crate) fn floor_nav(strips: &[[f32; 2]]) -> collision::nav::NavMesh {
    let triangles: Vec<[[f32; 3]; 3]> = strips
        .iter()
        .flat_map(|&[x0, x1]| {
            let floor = [[x0, -5.5], [x1, -5.5], [x1, 5.5], [x0, 5.5]].map(floor_at);
            [
                [floor[0], floor[1], floor[2]],
                [floor[0], floor[2], floor[3]],
            ]
        })
        .collect();
    collision::nav::NavMesh::build(&triangles, crate::walk::CLEARANCE * collision::UNIT)
}

/// How seat 0's player chooses in a walk probe, as the target block does
/// (`game::target_view`): from `stand` (the ground's own axes; `None`, the
/// entry), running forward its first `run_in` steps (already moving when
/// it chooses), then `choice` on object `object` of `kind`: asked at once
/// where it stands near enough, else walked to and asked on arriving; with
/// `cancel_at`, its own forward key that step of the walk cancels it.
pub struct Choosing {
    pub stand: Option<[f32; 2]>,
    pub run_in: usize,
    pub object: u32,
    pub kind: ObjectKind,
    pub choice: crate::target::Choice,
    pub cancel_at: Option<usize>,
}

/// A walk probe's run: the step the choice was asked (none if it was not),
/// whether the player's own command cancelled the walk, the step the run
/// ended on (`WALK_STEPS` if it never did), the last snapshot.
pub struct Walked {
    pub asked: Option<usize>,
    pub cancelled: bool,
    pub ended: usize,
    pub last: crate::Snapshot,
}

/// Seat 0's player of `world` choosing (`Choosing`), each step's snapshot
/// and notices given to `done` with whether the choice was asked yet,
/// which ends the run.
pub(crate) fn walk_and_choose(
    kept: &super::super::Level,
    world: &mut super::super::SimWorld,
    how: &Choosing,
    done: impl FnMut(bool, &crate::Snapshot, &[(Seat, crate::notice::Notice)]) -> bool,
) -> Result<Walked, String> {
    walk_and_choose_from(kept, world, how.stand.map(floor_at), how, done)
}

/// `walk_and_choose` with seat 0's player put at `from` first (its soles,
/// metres, in the level's own axes; `None`, where it stands), its
/// `Choosing::stand` unread: a walk in one of the games' own levels.
pub fn walk_and_choose_from(
    kept: &super::super::Level,
    world: &mut super::super::SimWorld,
    from: Option<[f32; 3]>,
    how: &Choosing,
    mut done: impl FnMut(bool, &crate::Snapshot, &[(Seat, crate::notice::Notice)]) -> bool,
) -> Result<Walked, String> {
    use crate::target::{Stride, Walk};
    use crate::{StepReason, TickInput};

    if let Some(at) = from {
        let mut players = world
            .world
            .query::<(&super::super::Avatar, &mut super::super::Player)>();
        for (_, mut player) in players.iter_mut(&mut world.world) {
            player.0.origin = crate::math::scale(at, 1.0 / collision::UNIT);
            player.0.origin[2] -= crate::motion::SOLE_Z;
        }
    }
    // A walk after another goes on from the world's tick.
    let first = world.tick() + 1;
    let mut last = crate::step(
        world,
        first,
        &TickInput::default(),
        8,
        StepReason::Authority,
    );
    let mut walk: Option<Walk> = None;
    let (mut asked, mut cancelled) = (None, false);
    for step in 0..WALK_STEPS {
        let now = 8 * step as u64;
        let ps = last
            .entities
            .iter()
            .find(|entity| entity.kind == crate::Kind::Avatar(crate::PcSlot(0)))
            .and_then(|entity| entity.player)
            .ok_or("no player")?;
        let state = |number: u32| {
            last.entities
                .iter()
                .find(|entity| matches!(entity.kind, crate::Kind::Object(_, i) if i == number))
                .and_then(|entity| entity.object)
                .unwrap_or(crate::ObjectState::default())
        };
        let to = crate::target::candidates(kept, &last, None)
            .iter()
            .find(|candidate| candidate.index == how.object)
            .map(|candidate| candidate.feet)
            .ok_or("the object is not a target")?;
        let mut input = TickInput::default();
        let ask = |input: &mut TickInput| -> Result<(), String> {
            let action = crate::target::ask(how.choice, how.object, how.kind)
                .ok_or("the choice asks the host nothing")?;
            input.act(Seat(0), action);
            Ok(())
        };
        let spot = crate::target::Spot::in_snapshot(
            kept,
            &last,
            (how.object, how.kind),
            how.choice,
            to,
            &ps,
        );
        if step < how.run_in {
            input.insert(
                Seat(0),
                crate::Command {
                    forward: 127,
                    ..crate::Command::default()
                },
            );
        } else if step == how.run_in {
            if Walk::near(&ps, spot) {
                asked = Some(step);
                ask(&mut input)?;
            } else {
                walk = Some(Walk::new(
                    kept, &state, &ps, how.object, spot, how.choice, now,
                ));
            }
        }
        if let Some(walking) = walk.as_mut().filter(|_| asked.is_none() && !cancelled) {
            match walking.stride(kept, &state, &ps, spot, now) {
                Stride::Steer(command) => {
                    let mine = crate::Command {
                        forward: if how.cancel_at == Some(step) { 127 } else { 0 },
                        ..crate::Command::default()
                    };
                    let (taken, cancel) =
                        crate::target::steer(Some(command), mine, crate::target::WALK_BREAKS);
                    cancelled = cancel;
                    input.insert(Seat(0), taken);
                }
                Stride::Arrived => {
                    asked = Some(step);
                    ask(&mut input)?;
                }
                Stride::Unreachable => walk = None,
            }
        }
        last = crate::step(
            world,
            first + step as u64 + 1,
            &input,
            8,
            StepReason::Authority,
        );
        if done(asked.is_some(), &last, &world.take_notices()) {
            return Ok(Walked {
                asked,
                cancelled,
                ended: step,
                last,
            });
        }
    }
    Ok(Walked {
        asked,
        cancelled,
        ended: WALK_STEPS,
        last,
    })
}

/// The player walks from the entry to a panel 4.2 m off and uses it
/// (`target::Walk`); with `cancel_at`, its own forward key that step
/// cancels the walk. Whether the panel's `OnUsed` told the player, and the
/// run.
fn walk_scenario(cancel_at: Option<usize>) -> Result<(bool, Walked), String> {
    use crate::module::{ObjectData, Placement};
    use crate::notice::Notice;

    const PANEL_AT: u32 = 2;
    let ground = crate::determinism::proving_ground();
    let mut data = (**ground.module().ok_or("the ground has no module")?).clone();
    data.placements.push(Placement::Own(ObjectData {
        kind: ObjectKind::Placeable,
        tag: "panel".into(),
        useable: true,
        scripts: vec![("OnUsed".into(), "probe_used".into())],
        ..ObjectData::unknown("panel", floor_at([-1.0, -3.0]), 0.0)
    }));
    let (kept, mut world) = walk_world(data, crate::combat::Sheet::dev_soldier())?;
    let mut told = false;
    let how = Choosing {
        stand: None,
        run_in: 0,
        object: PANEL_AT,
        kind: ObjectKind::Placeable,
        choice: crate::target::Choice::Use,
        cancel_at,
    };
    let walked = walk_and_choose(&kept, &mut world, &how, |_, _, notices| {
        told |= notices
            .iter()
            .any(|(_, notice)| *notice == Notice::Said("used".into()));
        told
    })?;
    Ok((told, walked))
}

/// Where the player starts for the counter walk, and the two floors either
/// side of the wall across (the ground's own x, metres), islands no way
/// joins: the wall stands for a shop's counter, its doorway shut.
const BEFORE_COUNTER: [f32; 2] = [-4.0, 3.0];
const COUNTER_FLOORS: [[f32; 2]; 2] = [[-7.5, -0.5], [0.5, 7.5]];

/// Where the shopkeeper stands behind the counter (the ground's own x,
/// metres, level with `BEFORE_COUNTER`): within a talk's reach of the
/// counter's near side but past where a walk arrives (Greeta Holda,
/// issue 204), and a step farther, out of reach.
const ACROSS_COUNTER: f32 = 3.0;
const PAST_COUNTER: f32 = 4.5;

/// A counter walk: the step Dialog was asked (none if never), whether the
/// shopkeeper's dialogue hook heard the player, and how far (metres,
/// across the floor) the player stood from it when it asked.
struct Countered {
    asked: Option<usize>,
    talked: bool,
    off: Option<f32>,
}

/// The player chooses Dialog on a creature standing `x` along the ground
/// behind the wall across, which no walk can come round
/// (`COUNTER_FLOORS`): walked as near as it gets, then asked where it
/// stands.
fn counter_scenario(x: f32) -> Result<Countered, String> {
    use crate::module::{ObjectData, Placement};
    use crate::notice::Notice;

    const KEEPER_AT: u32 = 2;
    let keeper = floor_at([x, BEFORE_COUNTER[1]]);
    let ground = crate::determinism::proving_ground();
    let mut data = (**ground.module().ok_or("the ground has no module")?).clone();
    data.placements.push(Placement::Own(ObjectData {
        kind: ObjectKind::Creature,
        tag: "keeper".into(),
        scripts: vec![("ScriptDialogue".into(), "probe_talk".into())],
        ..ObjectData::unknown("keeper", keeper, 0.0)
    }));
    let (kept, mut world) =
        walk_world_over(data, crate::combat::Sheet::dev_soldier(), &COUNTER_FLOORS)?;
    let how = Choosing {
        stand: Some(BEFORE_COUNTER),
        run_in: 0,
        object: KEEPER_AT,
        kind: ObjectKind::Creature,
        choice: crate::target::Choice::Talk,
        cancel_at: None,
    };
    let (mut talked, mut off) = (false, None);
    let walked = walk_and_choose(&kept, &mut world, &how, |asked, last, notices| {
        if asked && off.is_none() {
            off = last
                .entities
                .iter()
                .find(|entity| entity.kind == crate::Kind::Avatar(crate::PcSlot(0)))
                .map(|entity| crate::math::flat_distance(entity.position, keeper));
        }
        talked |= notices
            .iter()
            .any(|(_, notice)| *notice == Notice::Said("talked".into()));
        talked
    })?;
    Ok(Countered {
        asked: walked.asked,
        talked,
        off,
    })
}

/// Security on the proving ground's gate, locked (`OpenLockDC` the
/// player's Security takes out of combat): where the player starts (the
/// ground's own axes), how many steps it runs forward first, and whether
/// the gate has scripts (`OnFailToOpen`, `OnUnlock`, `OnOpen`).
const SECURITY_RUNS: [(&str, [f32; 2], usize, bool); 7] = [
    ("near", [-1.4, 0.4], 0, true),
    ("straight", [-4.0, 0.0], 0, true),
    ("straight_plain", [-4.0, 0.0], 0, false),
    ("angled", [-3.0, 3.5], 0, true),
    ("angled_other_side", [-5.0, -4.0], 0, true),
    ("far", [-7.0, 1.5], 0, true),
    ("already_moving", [-7.0, -0.5], 40, true),
];

/// A Security run: the step it was asked, the step the gate stood open
/// (none if it never did), the farthest the player went from where it was
/// asked (metres), what its player was told.
#[derive(Debug)]
struct Unlocked {
    asked: Option<usize>,
    open: Option<usize>,
    slid: f32,
    said: Vec<crate::notice::Notice>,
}

/// One press of Security on the gate (`SECURITY_RUNS`), as the target block
/// does it: walked to where out of reach, asked on arriving.
fn security_scenario(stand: [f32; 2], run_in: usize, scripted: bool) -> Result<Unlocked, String> {
    use crate::module::{Lock, Placement};
    use crate::notice::Notice;

    let ground = crate::determinism::proving_ground();
    let mut data = (**ground.module().ok_or("the ground has no module")?).clone();
    let Some(Placement::Own(gate)) = data.placements.first_mut() else {
        return Err("the ground's first object is not its door".into());
    };
    gate.opens = Opens::Locked;
    gate.lock = Some(Lock {
        open_dc: rules::interaction::checks::TAKEN,
        ..Lock::default()
    });
    if scripted {
        gate.scripts = vec![
            ("OnFailToOpen".into(), "probe_failed".into()),
            ("OnUnlock".into(), "probe_opened".into()),
            ("OnOpen".into(), "probe_opened".into()),
        ];
    }
    let mut sheet = crate::combat::Sheet::dev_soldier();
    sheet.skills[crate::combat::sheet::skills::SECURITY] = 4;
    let (kept, mut world) = walk_world(data, sheet)?;
    let how = Choosing {
        stand: Some(stand),
        run_in,
        object: GATE,
        kind: ObjectKind::Door,
        choice: crate::target::Choice::Unlock { spike: None },
        cancel_at: None,
    };
    let feet = |snapshot: &crate::Snapshot| {
        snapshot
            .entities
            .iter()
            .find(|entity| entity.kind == crate::Kind::Avatar(crate::PcSlot(0)))
            .map(|entity| entity.position)
    };
    let (mut from, mut slid, mut said, mut open) = (None, 0.0_f32, Vec::new(), false);
    let walked = walk_and_choose(&kept, &mut world, &how, |asked, last, notices| {
        said.extend(
            notices
                .iter()
                .filter(|(_, notice)| !matches!(notice, Notice::Sound(_)))
                .map(|(_, notice)| notice.clone()),
        );
        if from.is_none() && asked {
            from = feet(last);
        }
        if let (Some(from), Some(now)) = (from, feet(last)) {
            slid = slid.max(crate::math::flat_distance(from, now));
        }
        let gate = last
            .entities
            .iter()
            .find(|entity| matches!(entity.kind, crate::Kind::Object(_, GATE)))
            .and_then(|entity| entity.object);
        open = gate.is_some_and(|gate| gate.state != 0);
        open
    })?;
    Ok(Unlocked {
        asked: walked.asked,
        open: open.then_some(walked.ended),
        slid,
        said,
    })
}

/// Where the gate's action points stand in its own frame (metres; x
/// through the doorway): one before it and one behind, as a KOTOR door's
/// closed walkmesh keeps them (`dor_lts050.dwk`: 0.9 m off its middle).
const GATE_POINTS: [[f32; 3]; 2] = [[-0.9, 0.0, 0.0], [0.9, 0.0, 0.0]];

/// Where the player starts for the door walk: beside the wall, 4 m along
/// it from the doorway (the old walk to within 1.6 m of the door's middle
/// ended against the wall's face).
const ALONG_WALL: [f32; 2] = [-1.0, 4.0];

/// The gate's walk and close (QUIRKS.md Q-0330): the gate given action
/// points (`GATE_POINTS`) and its `OnOpen` and `OnClosed`; the player from
/// `ALONG_WALL` chooses Open, is walked to the point on its side and opens
/// it, then chooses Close where it stands. Where it stood when it asked to
/// open (the ground's own axes), whether the gate stood open, and whether
/// it was closed by the choice with its `OnClosed` heard.
fn door_scenario() -> Result<([f32; 2], bool, bool), String> {
    use crate::module::Placement;
    use crate::notice::Notice;

    let ground = crate::determinism::proving_ground();
    let mut data = (**ground.module().ok_or("the ground has no module")?).clone();
    let Some(Placement::Own(gate)) = data.placements.first_mut() else {
        return Err("the ground's first object is not its door".into());
    };
    gate.use_points = GATE_POINTS.to_vec();
    gate.scripts = vec![
        ("OnOpen".into(), "probe_opened".into()),
        ("OnClosed".into(), "probe_closed".into()),
    ];
    let (kept, mut world) = walk_world(data, crate::combat::Sheet::dev_soldier())?;
    let gate_state = |snapshot: &crate::Snapshot| {
        snapshot
            .entities
            .iter()
            .find(|entity| matches!(entity.kind, crate::Kind::Object(_, GATE)))
            .and_then(|entity| entity.object)
            .map_or(0, |gate| gate.state)
    };
    let choose = |choice| Choosing {
        stand: None,
        run_in: 0,
        object: GATE,
        kind: ObjectKind::Door,
        choice,
        cancel_at: None,
    };
    let (mut stood, mut opened) = (None, false);
    let open = Choosing {
        stand: Some(ALONG_WALL),
        ..choose(crate::target::Choice::Open)
    };
    walk_and_choose(&kept, &mut world, &open, |asked, last, _| {
        if asked && stood.is_none() {
            stood = last
                .entities
                .iter()
                .find(|entity| entity.kind == crate::Kind::Avatar(crate::PcSlot(0)))
                .map(|entity| entity.position);
        }
        opened = gate_state(last) != 0;
        opened
    })?;
    let mut heard = false;
    let close = choose(crate::target::Choice::Close);
    let closed = walk_and_choose(&kept, &mut world, &close, |_, _, notices| {
        heard |= notices
            .iter()
            .any(|(_, notice)| *notice == Notice::Said("closed".into()));
        heard
    })?;
    let stood = stood.ok_or("the open was never asked")?;
    // Back on the ground's own axes.
    let (o, ex, ey) = (
        floor_at([0.0, 0.0]),
        floor_at([1.0, 0.0]),
        floor_at([0.0, 1.0]),
    );
    let rel = crate::math::sub(stood, o);
    let axis = |to: [f32; 3]| crate::math::sub(to, o);
    let on = |a: [f32; 3]| rel[0] * a[0] + rel[1] * a[1];
    Ok((
        [on(axis(ex)), on(axis(ey))],
        opened,
        heard && gate_state(&closed.last) == 0,
    ))
}

/// What the gate's `OnOpen` told the player through the player's closes
/// and opens (QUIRKS.md Q-0330a).
struct Reopened {
    /// The opener's tag each run of `OnOpen` told, in order.
    told: Vec<String>,
    /// How many runs had been told after the player's first open, after the
    /// player's reopen, after the gate's heartbeat opened it, and after the
    /// player's last reopen.
    after: [usize; 4],
    /// Whether the gate still remembered a player's close once its heartbeat
    /// had opened it.
    remembered: bool,
}

fn reopen_scenario() -> Result<Reopened, String> {
    use crate::module::Placement;
    use crate::notice::Notice;
    use crate::target::Choice::{Close, Open};
    use crate::{StepReason, TickInput};

    const SETTLE_STEPS: usize = 100;
    const HEARTBEAT_STEPS: usize = 2000;
    let ground = crate::determinism::proving_ground();
    let mut data = (**ground.module().ok_or("the ground has no module")?).clone();
    let Some(Placement::Own(gate)) = data.placements.first_mut() else {
        return Err("the ground's first object is not its door".into());
    };
    gate.use_points = GATE_POINTS.to_vec();
    gate.scripts = vec![
        ("OnOpen".into(), "probe_opened_by".into()),
        ("OnHeartbeat".into(), "probe_opens_itself".into()),
    ];
    let (kept, mut world) = walk_world_over_with(
        data,
        crate::combat::Sheet::dev_soldier(),
        &[[-7.5, 7.5]],
        npc_library(),
    )?;
    let gate_of = |snapshot: &crate::Snapshot| {
        snapshot
            .entities
            .iter()
            .find(|entity| matches!(entity.kind, crate::Kind::Object(_, GATE)))
            .and_then(|entity| entity.object)
            .unwrap_or_default()
    };
    let hear = |told: &mut Vec<String>, notices: &[(Seat, Notice)]| {
        for (_, notice) in notices {
            if let Notice::Said(tag) = notice {
                told.push(tag.clone());
            }
        }
    };
    let mut told = Vec::new();
    let by_player = |world: &mut super::super::SimWorld,
                     told: &mut Vec<String>,
                     choice,
                     stand,
                     until_open: bool|
     -> Result<usize, String> {
        let how = Choosing {
            stand,
            run_in: 0,
            object: GATE,
            kind: ObjectKind::Door,
            choice,
            cancel_at: None,
        };
        let mut settled = 0;
        walk_and_choose(&kept, world, &how, |_, last, notices| {
            hear(told, notices);
            if (gate_of(last).state != 0) == until_open {
                settled += 1;
            }
            settled >= SETTLE_STEPS
        })?;
        Ok(told.len())
    };
    let opened = by_player(&mut world, &mut told, Open, Some(ALONG_WALL), true)?;
    by_player(&mut world, &mut told, Close, None, false)?;
    let reopened = by_player(&mut world, &mut told, Open, None, true)?;
    by_player(&mut world, &mut told, Close, None, false)?;
    let mut tick = world.tick();
    let mut idle = |world: &mut super::super::SimWorld, told: &mut Vec<String>| {
        tick += 1;
        let step = crate::step(world, tick, &TickInput::default(), 8, StepReason::Authority);
        hear(told, &world.take_notices());
        gate_of(&step)
    };
    let mut after_script = crate::ObjectState::default();
    for _ in 0..HEARTBEAT_STEPS {
        if after_script.state != 0 {
            break;
        }
        after_script = idle(&mut world, &mut told);
    }
    if after_script.state == 0 {
        return Err("the gate's heartbeat never opened it".into());
    }
    for _ in 0..SETTLE_STEPS {
        idle(&mut world, &mut told);
    }
    let scripted = told.len();
    by_player(&mut world, &mut told, Close, None, false)?;
    let reopened_again = by_player(&mut world, &mut told, Open, None, true)?;
    Ok(Reopened {
        told,
        after: [opened, reopened, scripted, reopened_again],
        remembered: after_script.player_closed,
    })
}

/// The walk's checks: from the entry the player walks to a panel out of
/// reach, steered by `target::Walk` in place of its keys, and uses it on
/// arriving (its `OnUsed` tells it); its own forward key on the way
/// cancels the walk and nothing is used; two runs end the same; from
/// beside the wall the player walks to the gate's action point on its side
/// (KOTOR's `CSWSCreature::GetUseRange`), off the wall's face, and opens
/// it, then closes it with Close, its `OnClosed` heard (QUIRKS.md Q-0330);
/// Dialog on a creature behind a counter no walk comes round is asked
/// where the walk comes no nearer, within a talk's reach, and is not past
/// it (issue 204). For the approved test `use_walk`.
pub fn walk_probes() -> Vec<(&'static str, Result<String, String>)> {
    let check = |ok: bool, what: String| if ok { Ok(what) } else { Err(what) };
    let door = match door_scenario() {
        Ok((stood, opened, closed)) => {
            let [px, py, _] = GATE_POINTS[0];
            let off_point = ((stood[0] - px).powi(2) + (stood[1] - py).powi(2)).sqrt();
            vec![
                (
                    "walk_to_door_action_point",
                    check(
                        opened
                            && off_point <= crate::target::door_point_reach()
                            && stood[0] <= -DOOR_FACE_CLEAR_M,
                        format!(
                            "opened {opened}, stood at {stood:?}, {off_point:.2} m off the point"
                        ),
                    ),
                ),
                (
                    "door_closed_by_choice",
                    check(closed, format!("closed with its OnClosed {closed}")),
                ),
            ]
        }
        Err(why) => vec![("door_scenario", Err(why))],
    };
    let door = door
        .into_iter()
        .chain([(
            "door_reopened_quietly",
            reopen_scenario().and_then(|ran| {
                let by_gate = |at: usize| ran.told.get(at).is_some_and(|tag| tag == "gate");
                check(
                    ran.after == [1, 1, 2, 2]
                        && ran.told.len() == 2
                        && !by_gate(0)
                        && by_gate(1)
                        && !ran.remembered,
                    format!(
                        "OnOpen told {:?} in all. The runs told by each step were {:?}. The gate still remembered a player's close after its heartbeat opened it: {}.",
                        ran.told, ran.after, ran.remembered
                    ),
                )
            }),
        )])
        .collect::<Vec<_>>();
    let ((used, walked), (cancel_used, cancelled)) =
        match (walk_scenario(None), walk_scenario(Some(20))) {
            (Ok(walked), Ok(cancelled)) => (walked, cancelled),
            (Err(why), _) | (_, Err(why)) => return vec![("walk_scenario", Err(why))],
        };
    let again = walk_scenario(None).map(|(_, walked)| walked.last.hash());
    let mut checks = vec![
        (
            "walk_arrives_and_uses",
            check(
                walked.asked.is_some_and(|step| step > 20) && used,
                format!("arrived at step {:?}, used {used}", walked.asked),
            ),
        ),
        (
            "walk_cancelled",
            check(
                cancelled.cancelled && cancelled.asked.is_none() && !cancel_used,
                format!(
                    "cancelled {}, arrived {:?}, used {cancel_used}",
                    cancelled.cancelled, cancelled.asked
                ),
            ),
        ),
        (
            "walk_same_every_run",
            check(
                again.as_ref().is_ok_and(|hash| *hash == walked.last.hash()),
                format!("{again:?}"),
            ),
        ),
    ];
    checks.extend(door);
    let talk =
        crate::target::Spot::plain([0.0; 3], crate::target::Choice::Talk, ObjectKind::Creature);
    checks.push((
        "talk_across_counter",
        counter_scenario(ACROSS_COUNTER).and_then(|ran| {
            check(
                ran.talked
                    && ran
                        .off
                        .is_some_and(|off| off > talk.within && off <= talk.reach),
                format!(
                    "asked at step {:?} from {:?} m (a walk arrives within {:.1} m), talked {}",
                    ran.asked, ran.off, talk.within, ran.talked
                ),
            )
        }),
    ));
    checks.push((
        "counter_out_of_reach",
        counter_scenario(PAST_COUNTER).and_then(|ran| {
            check(
                ran.asked.is_none() && !ran.talked,
                format!("asked at step {:?}, talked {}", ran.asked, ran.talked),
            )
        }),
    ));
    checks.push((
        "walk_to_placeable_action_point",
        placeable_point_scenario().and_then(|(asked, used, off)| {
            check(
                asked.is_some() && used && off <= crate::containers::REACH,
                format!("asked at step {asked:?}, used {used}, {off:.2} m off point"),
            )
        }),
    ));
    checks.push((
        "walk_to_placeable_drawn_shape",
        drawn_walk_scenario().and_then(|(shaped, bare)| {
            check(
                shaped && !bare,
                format!("near with drawn shape {shaped}, without {bare}"),
            )
        }),
    ));
    checks
}

/// A placeable standing behind the wall (`x = 3`) with an action point on
/// the player's side (`x = -1`), reached and used on its action point
/// rather than stalled at the center (`Spot::of`, `placeable_point`).
fn placeable_point_scenario() -> Result<(Option<usize>, bool, f32), String> {
    use crate::module::{ObjectData, Placement};
    use crate::notice::Notice;

    const PANEL_AT: u32 = 2;
    let placed = floor_at([3.0, BEFORE_COUNTER[1]]);
    let point = floor_at([-1.0, BEFORE_COUNTER[1]]);
    let ground = crate::determinism::proving_ground();
    let mut data = (**ground.module().ok_or("the ground has no module")?).clone();
    data.placements.push(Placement::Own(ObjectData {
        kind: ObjectKind::Placeable,
        tag: "panel".into(),
        useable: true,
        use_points: vec![crate::math::sub(point, placed)],
        scripts: vec![("OnUsed".into(), "probe_used".into())],
        ..ObjectData::unknown("panel", placed, 0.0)
    }));
    let (kept, mut world) =
        walk_world_over(data, crate::combat::Sheet::dev_soldier(), &COUNTER_FLOORS)?;
    let how = Choosing {
        stand: Some([-5.0, BEFORE_COUNTER[1]]),
        run_in: 0,
        object: PANEL_AT,
        kind: ObjectKind::Placeable,
        choice: crate::target::Choice::Use,
        cancel_at: None,
    };
    let (mut used, mut off) = (false, f32::MAX);
    let walked = walk_and_choose(&kept, &mut world, &how, |asked, last, notices| {
        if asked && off == f32::MAX {
            off = last
                .entities
                .iter()
                .find(|entity| entity.kind == crate::Kind::Avatar(crate::PcSlot(0)))
                .map_or(f32::MAX, |entity| {
                    crate::math::flat_distance(entity.position, point)
                });
        }
        used |= notices
            .iter()
            .any(|(_, notice)| *notice == Notice::Said("used".into()));
        used
    })?;
    Ok((walked.asked, used, off))
}

/// A placeable at the origin without `use_points` whose drawn shape extends
/// 3 m toward the player standing at 3.5 m: `Spot::in_snapshot` targets the
/// shape's front face (`body_point`), making `Walk::near` true with the shape
/// and false without it.
fn drawn_walk_scenario() -> Result<(bool, bool), String> {
    use crate::module::{ObjectData, Placement};
    use collision::{Contents, LevelBuilder, Tag};
    let near = |shaped: bool| -> Result<bool, String> {
        let mut builder = LevelBuilder::new();
        builder.aabb(
            [-10.0, -10.0, -0.2],
            [10.0, 10.0, 0.0],
            Tag::level(Contents::SOLID, 1),
        );
        if shaped {
            builder.aabb(
                [-0.5, -1.0, 0.0],
                [3.0, 1.0, 1.5],
                Tag {
                    entity: Some(0),
                    states: 1,
                    ..Tag::level(Contents::SHAPE | Contents::NONWALK, 0)
                },
            );
        }
        let ground = crate::determinism::proving_ground();
        let mut module = (**ground.module().ok_or("the ground has no module")?).clone();
        module.placements = vec![Placement::Own(ObjectData::bare(
            ObjectKind::Placeable,
            "hyperdrive",
            [0.0; 3],
        ))];
        let level = super::super::Level::new(
            "shaped",
            std::sync::Arc::new(builder.build()),
            std::sync::Arc::new(crate::motion::AnimTable::stand_in()),
        )
        .with_module(module);
        let kept = level.clone();
        let mut world = super::super::SimWorld::new(
            crate::WorldConfig {
                seed: 1,
                seats: 1,
                wanderers: 0,
                spawn: [-5.0, 0.0, 0.0],
                yaw: 0.0,
                sheet: crate::combat::Sheet::dev_soldier(),
                guests: crate::Guests::Avatars,
            },
            level,
        )
        .map_err(|error| error.to_string())?;
        let snapshot = crate::step(
            &mut world,
            1,
            &crate::TickInput::default(),
            8,
            crate::StepReason::Authority,
        );
        let me = [3.5, 0.0, 0.0];
        let player = crate::motion::MotionState::standing(me.map(|v| v / collision::UNIT), 0.0);
        let spot = crate::target::Spot::in_snapshot(
            &kept,
            &snapshot,
            (0, ObjectKind::Placeable),
            crate::target::Choice::Use,
            [0.0; 3],
            &player,
        );
        Ok(crate::target::Walk::near(&player, spot))
    };
    Ok((near(true)?, near(false)?))
}

/// How far off the door's face (metres) the player stands, at least,
/// having walked to its action point (`walk_probes`).
const DOOR_FACE_CLEAR_M: f32 = 0.5;

/// Security chosen once on a locked door (owner's playtest, 2026-10-25:
/// "sometimes needs two clicks"): from near, straight on, at an angle,
/// from afar, already running, with the door's scripts and without, one
/// press picks the lock and opens the door, walked to where out of reach;
/// the player stands within the use's own stay from where it asked (a walk
/// arriving at a run used to slide it past, breaking the use off
/// unheard). For the approved test `security_walk`.
pub fn security_walk_probes() -> Vec<(String, Result<String, String>)> {
    use crate::notice::Notice;
    SECURITY_RUNS
        .iter()
        .map(|&(name, stand, run_in, scripted)| {
            let ran = security_scenario(stand, run_in, scripted).and_then(|ran| {
                let what = format!("{ran:?}");
                let picked = ran
                    .said
                    .iter()
                    .any(|said| matches!(said, Notice::Check { success: true, .. }));
                let stood = ran.slid <= rules::interaction::skill_uses::STAY_M;
                if ran.asked.is_some() && ran.open.is_some() && picked && stood {
                    Ok(what)
                } else {
                    Err(what)
                }
            });
            (format!("security_one_press_{name}"), ran)
        })
        .collect()
}

/// Checks placeable line of sight when `use_points` are present:
/// 1. A placeable whose body is visible within reach succeeds even when its
///    action point lies behind a solid wall (such as Dxun's `perim_sensor`).
/// 2. A placeable whose body and action point are both behind a wall is still
///    refused.
pub fn action_point_sight_probes() -> Vec<(&'static str, Result<String, String>)> {
    use crate::action::{Action, Verb};
    use crate::combat::Sheet;
    use crate::determinism::TURN_DEGREES;
    use crate::module::{ObjectData, ObjectKind, Placement};
    use crate::notice::Notice;
    use crate::{Seat, StepReason, TickInput, WorldConfig};
    use fmt_odyssey::ncs::{Const, Op};
    use script_ncs::probes::Asm;

    let check = |ok: bool, what: String| if ok { Ok(what) } else { Err(what) };
    let floor_at = |[x, y]: [f32; 2]| crate::determinism::ground_point(x, y, 0.0);

    let catalog = r#"
// 0
void SendMessageToPC(object oPlayer, string szMessage);
// 1
object GetFirstPC();
"#;
    let mut used = Asm::default();
    used.op(Op::Const(Const::String(b"used".to_vec())))
        .op(Op::Action {
            routine: 1,
            args: 0,
        })
        .op(Op::Action {
            routine: 0,
            args: 2,
        })
        .op(Op::Retn);
    let library = crate::probe::library(catalog, [("probe_used", used.build())]);

    let ground = crate::determinism::proving_ground();
    let mut data = (**ground.module().unwrap()).clone();
    data.entry.position = floor_at([-1.5, 3.0]);
    data.entry.yaw = TURN_DEGREES;
    let visible_index = data.placements.len() as u32;
    data.placements.push(Placement::Own(ObjectData {
        kind: ObjectKind::Placeable,
        tag: "sensor_wall".into(),
        useable: true,
        yaw: TURN_DEGREES,
        use_points: vec![[0.6, 0.0, 0.0]],
        scripts: vec![("OnUsed".into(), "probe_used".into())],
        ..ObjectData::unknown("sensor_wall", floor_at([-0.3, 3.0]), 0.0)
    }));
    let hidden_index = data.placements.len() as u32;
    data.placements.push(Placement::Own(ObjectData {
        kind: ObjectKind::Placeable,
        tag: "behind_wall".into(),
        useable: true,
        yaw: TURN_DEGREES,
        use_points: vec![[0.5, 0.0, 0.0]],
        scripts: vec![("OnUsed".into(), "probe_used".into())],
        ..ObjectData::unknown("behind_wall", floor_at([0.3, 3.0]), 0.0)
    }));
    let level = ground.with_module(data).with_scripts(library);

    let mut world = match super::super::SimWorld::new(
        WorldConfig {
            seed: 1,
            seats: 1,
            wanderers: 0,
            spawn: floor_at([-1.5, 3.0]),
            yaw: TURN_DEGREES,
            sheet: Sheet::dev_soldier(),
            guests: crate::Guests::Avatars,
        },
        level,
    ) {
        Ok(world) => world,
        Err(error) => return vec![("action_point_sight_world", Err(error.to_string()))],
    };

    let empty = TickInput::default();
    let snap = crate::step(&mut world, 1, &empty, 8, StepReason::Authority);
    let _ = world.take_notices();
    let player_motion = snap
        .own(Seat(0))
        .and_then(|e| e.player)
        .unwrap_or(crate::motion::MotionState::standing([0.0; 3], 0.0));

    let visible_may = world.may_use(&player_motion, visible_index, Verb::Use);
    let mut use_visible = TickInput::default();
    use_visible.act(
        Seat(0),
        Action::Use {
            object: visible_index,
            verb: Verb::Use,
        },
    );
    crate::step(&mut world, 2, &use_visible, 8, StepReason::Authority);
    let visible_used = world
        .take_notices()
        .iter()
        .any(|(_, n)| *n == Notice::Said("used".into()));

    let hidden_may = world.may_use(&player_motion, hidden_index, Verb::Use);
    let mut use_hidden = TickInput::default();
    use_hidden.act(
        Seat(0),
        Action::Use {
            object: hidden_index,
            verb: Verb::Use,
        },
    );
    crate::step(&mut world, 3, &use_hidden, 8, StepReason::Authority);
    let hidden_used = world
        .take_notices()
        .iter()
        .any(|(_, n)| *n == Notice::Said("used".into()));

    vec![
        (
            "visible_body_with_occluded_action_point",
            check(
                visible_may && visible_used,
                format!("may_use={visible_may}, used={visible_used}"),
            ),
        ),
        (
            "both_body_and_action_point_occluded_refused",
            check(
                !hidden_may && !hidden_used,
                format!("may_use={hidden_may}, used={hidden_used}"),
            ),
        ),
    ]
}

/// P1 probe: `ActionUnlockObject` fails when `KeyRequired` is set (keeping
/// `001ebo` airlock doors locked across `a_open_door` / `a_lock_door`), while
/// still unlocking a normal lock without `KeyRequired`.
pub fn key_required_unlock_action_probes() -> Vec<(&'static str, Result<String, String>)> {
    use crate::module::Placement;
    use crate::{StepReason, TickInput, WorldConfig};
    use fmt_odyssey::ncs::{Const, Op};
    use script_ncs::probes::Asm;

    let check = |ok: bool, what: String| if ok { Ok(what) } else { Err(what) };
    let catalog = r#"
// 0
void ActionUnlockObject(object oTarget);
"#;
    let run = |key_required: bool| -> Result<bool, String> {
        let mut unlock = Asm::default();
        unlock
            .op(Op::Const(Const::Object(0)))
            .op(Op::Action {
                routine: 0,
                args: 1,
            })
            .op(Op::Retn);
        let library = crate::probe::library(catalog, [("probe_unlock_itself", unlock.build())]);
        let ground = crate::determinism::proving_ground();
        let mut data = (**ground.module().ok_or("no ground module")?).clone();
        let Some(Placement::Own(gate)) = data.placements.first_mut() else {
            return Err("first object is not gate".into());
        };
        gate.opens = Opens::Locked;
        gate.scripts = vec![("OnHeartbeat".into(), "probe_unlock_itself".into())];
        gate.lock = Some(crate::module::Lock {
            lockable: false,
            key_required,
            ..crate::module::Lock::default()
        });
        let level = ground.with_module(data).with_scripts(library);
        let mut world = super::super::SimWorld::new(
            WorldConfig {
                wanderers: 0,
                ..WorldConfig::one_seat()
            },
            level,
        )
        .map_err(|e| e.to_string())?;
        let mut last = world.snapshot();
        for tick in 1..=SELF_OPEN_STEPS {
            last = crate::step(
                &mut world,
                tick as u64,
                &TickInput::default(),
                8,
                StepReason::Authority,
            );
        }
        let is_locked = last
            .entities
            .iter()
            .find(|entity| matches!(entity.kind, crate::Kind::Object(_, GATE)))
            .and_then(|entity| entity.object)
            .is_some_and(|object| object.locked(Opens::Locked));
        Ok(is_locked)
    };

    let result = (run(true), run(false));
    vec![(
        "key_required_refuses_action_unlock",
        match result {
            (Ok(locked_with_key), Ok(locked_without_key)) => check(
                locked_with_key && !locked_without_key,
                format!(
                    "key_required=true locked={locked_with_key}, false locked={locked_without_key}"
                ),
            ),
            (Err(e), _) | (_, Err(e)) => Err(e),
        },
    )]
}

/// G5 probe: an opening door whose `open_ms` is 1000 keeps its closed
/// collision and line of sight for all of those 1000 ms, as the games keep
/// a door's closed walkmesh until its model's `door` event or the end of
/// its opening clip (`session::door_open_ms`). Then the walker pressing
/// against it walks through.
pub fn door_opening_blocks_probes() -> Vec<(&'static str, Result<String, String>)> {
    use crate::action::{Action, Verb};
    use crate::determinism::TURN_DEGREES;
    use crate::input::{Command, Seat};
    use crate::math::scale;
    use crate::{StepReason, TickInput, WorldConfig};
    use collision::{Contents, Extents};

    let check = |ok: bool, what: String| if ok { Ok(what) } else { Err(what) };
    let ground = crate::determinism::proving_ground();
    let spawn = floor_at(NEAR);
    let door = floor_at([0.0, 0.0]);
    let mut data = (**ground.module().unwrap()).clone();
    data.entry.position = spawn;
    data.entry.yaw = TURN_DEGREES;
    if let Some(crate::module::Placement::Own(door_obj)) = data.placements.get_mut(GATE as usize) {
        door_obj.open_ms = 1000;
    }
    let level = ground.clone().with_module(data);
    let mut world = match super::super::SimWorld::new(
        WorldConfig {
            wanderers: 0,
            ..WorldConfig::one_seat()
        },
        level,
    ) {
        Ok(world) => world,
        Err(error) => return vec![("door_opening_world", Err(error.to_string()))],
    };

    let mut open = TickInput::default();
    open.act(
        Seat(0),
        Action::Use {
            object: GATE,
            verb: Verb::Open,
        },
    );
    let opened = crate::step(&mut world, 1, &open, 8, StepReason::Authority);
    let is_open = opened
        .entities
        .iter()
        .find(|e| e.kind == crate::Kind::Object(ObjectKind::Door, GATE))
        .and_then(|e| e.object)
        .is_some_and(|o| o.state != 0);
    let from = floor_at([-1.0, 0.0]);
    let beyond = floor_at([1.0, 0.0]);
    let ray_clear = |level: &crate::Level, snapshot: &crate::Snapshot| -> bool {
        let states = level.states_in(snapshot);
        level.with(states.as_deref(), |cw| {
            let a = [from[0], from[1], from[2] + 1.0];
            let b = [beyond[0], beyond[1], beyond[2] + 1.0];
            cw.trace(a, b, &Extents::POINT, Contents::SOLID).fraction == 1.0
        })
    };
    let blocked_ray = !ray_clear(world.level(), &opened);

    let mut walk = TickInput::default();
    walk.insert(
        Seat(0),
        Command {
            forward: 127,
            ..Command::default()
        },
    );
    let (sin, cos) = TURN_DEGREES.to_radians().sin_cos();
    let local_x = |pos: [f32; 3]| (pos[0] - door[0]) * cos + (pos[1] - door[1]) * sin;
    let mut tick = 1u64;
    let mut walk_for = |ticks: u32, world: &mut super::super::SimWorld| {
        let mut last = None;
        for _ in 0..ticks {
            tick += 1;
            last = Some(crate::step(world, tick, &walk, 8, StepReason::Authority));
        }
        last.expect("at least one tick")
    };
    let short_of_door = |snapshot: &crate::Snapshot| {
        snapshot
            .own(Seat(0))
            .is_some_and(|e| local_x(e.position) < 0.0)
    };
    // 320 ms into the door's 1000 ms: it blocks the walker.
    let early = walk_for(40, &mut world);
    let blocked_walk = short_of_door(&early);
    // 880 ms in, past three quarters of its 1000 ms: it still blocks the
    // walker and the line through it.
    let late = walk_for(70, &mut world);
    let held_walk = short_of_door(&late);
    let held_ray = !ray_clear(world.level(), &late);
    // 1680 ms in: the door let the walker through.
    let later = walk_for(100, &mut world);
    let cleared_ray = ray_clear(world.level(), &later);
    let walked_through = later.own(Seat(0)).is_some_and(|e| {
        let _ = scale(e.position, 1.0);
        local_x(e.position) > 0.2
    });

    vec![(
        "door_opening_blocks_until_clear",
        check(
            is_open
                && blocked_ray
                && blocked_walk
                && held_walk
                && held_ray
                && cleared_ray
                && walked_through,
            format!(
                "is_open={is_open}, blocked_ray={blocked_ray}, blocked_walk={blocked_walk}, held_walk={held_walk}, held_ray={held_ray}, cleared_ray={cleared_ray}, walked_through={walked_through}"
            ),
        ),
    )]
}

/// P4 & P5 probes: during a world-holding cutscene, a party companion with a
/// scripted move goal (`101per` Kreia) opens and walks through an unlocked closed
/// door, and a party companion with queued `Action::Door` (`106per` Atton) walks
/// to a distant closed door rather than standing idle.
///
/// In P5 the door is locked (issue 1108). Without the door's key the
/// companion's opening fails. The door stays shut, the action ends, and the
/// door records the companion as its last opener for its `OnFailToOpen`.
/// The door then opens itself, though it is locked, as Peragus's hangar door
/// opens after T3-M4 unlocks it. With the door's key in the party's bag, the
/// companion unlocks the door, opens it and uses the key up.
pub fn companion_door_walk_during_held_probes() -> Vec<(&'static str, Result<String, String>)> {
    use crate::combat::Sheet;
    use crate::determinism::TURN_DEGREES;
    use crate::input::{Command, Seat};
    use crate::module::{ObjectData, Placement};
    use crate::script::actions::{Action as ScriptAction, Goal, Queued};
    use crate::script::dialogue::Conversation;
    use crate::script::party::Npc;
    use crate::{StepReason, TickInput, WorldConfig};
    use script_ncs::vm::ObjectId;

    let check = |ok: bool, what: String| if ok { Ok(what) } else { Err(what) };
    let ground = crate::determinism::proving_ground();
    let spawn = floor_at([-2.0, -2.0]);
    let companion_start = floor_at([-2.0, 0.0]);
    let door_at = floor_at([0.0, 0.0]);
    let goal_beyond = floor_at([2.0, 0.0]);
    let (sin, cos) = TURN_DEGREES.to_radians().sin_cos();
    let local_x = |pos: [f32; 3]| (pos[0] - door_at[0]) * cos + (pos[1] - door_at[1]) * sin;

    let mut data = (**ground.module().unwrap()).clone();
    data.entry.position = spawn;
    data.entry.yaw = TURN_DEGREES;
    let buddy_idx = data.placements.len() as u32;
    data.placements.push(Placement::Own(ObjectData {
        template: "buddy".into(),
        ..ObjectData::creature("buddy", "buddy", companion_start, Sheet::commoner())
    }));
    let wp_idx = data.placements.len() as u32;
    data.placements.push(Placement::Own(ObjectData {
        template: "wp_beyond".into(),
        ..ObjectData::creature("wp_beyond", "wp_beyond", goal_beyond, Sheet::commoner())
    }));
    let empty_lib = || crate::probe::library::<&str>("", []);
    let nav = floor_nav(&[[-7.5, 7.5]]);
    let level = ground
        .clone()
        .with_module(data)
        .with_scripts(empty_lib())
        .with_nav(nav.clone());
    let mut world = match super::super::SimWorld::new(
        WorldConfig {
            wanderers: 0,
            ..WorldConfig::one_seat()
        },
        level,
    ) {
        Ok(world) => world,
        Err(error) => return vec![("companion_door_walk_setup", Err(error.to_string()))],
    };

    let mut tick = 1u64;
    let mut still = TickInput::default();
    still.insert(Seat(0), Command::default());
    let s0 = crate::step(&mut world, tick, &still, 8, StepReason::Authority);
    let player_id = s0.body(Seat(0)).map(|e| e.id.0).unwrap_or(1);
    let creature_id = |idx: u32| {
        s0.entities
            .iter()
            .find(|e| e.kind == crate::Kind::Object(ObjectKind::Creature, idx))
            .map(|e| e.id.0)
    };
    let Some((buddy_id, wp_id)) = creature_id(buddy_idx).zip(creature_id(wp_idx)) else {
        return vec![(
            "companion_door_walk_setup",
            Err("missing buddy or target".into()),
        )];
    };

    // Mark buddy as a party companion led by Seat(0), hold world via paused
    // party conversation, step 1 tick so Talking/Held.world activate, then
    // set scripted Action::Move(Object) + Goal through the closed door (P4).
    {
        let mut creatures = world
            .world
            .query::<(&super::super::Id, &mut super::super::Fighting)>();
        for (id, mut fighting) in creatures.iter_mut(&mut world.world) {
            if id.0.0 == buddy_id {
                fighting.0.mind.leader = Some(Seat(0));
            }
        }
    }
    let mut state = world.script_state().clone();
    state.party.available.insert(
        0,
        Npc {
            template: "buddy".into(),
            object: None,
            kept: None,
            template_data: None,
        },
    );
    state.party.join(0, buddy_id);
    state.talk.conversations.push(Conversation {
        id: 1,
        dialog: "probe_held".into(),
        owner: ObjectId(player_id),
        pc: ObjectId(player_id),
        asker: ObjectId(player_id),
        partner: ObjectId::INVALID,
        entry: 0,
        speaker: ObjectId(player_id),
        replies: Vec::new(),
        shown_ms: 0,
        until_ms: u64::MAX,
        auto: false,
        paused: true,
        marks: Default::default(),
        camera: 0,
        listener: ObjectId(player_id),
        joined: Vec::new(),
        party: true,
        locked: true,
        asking: ObjectId::INVALID,
        ..crate::script::dialogue_probes::conversation()
    });
    world.set_script_state(state);
    tick += 1;
    let _ = crate::step(&mut world, tick, &still, 8, StepReason::Authority);

    let mut state = world.script_state().clone();
    state.actions.insert(
        buddy_id,
        vec![Queued {
            action: ScriptAction::Move {
                to: crate::script::actions::Target::Object(ObjectId(wp_id)),
                range: 0.3,
                run: true,
                force_ms: None,
            },
            started_ms: None,
        }],
    );
    state.goals.insert(
        buddy_id,
        Goal {
            point: goal_beyond,
            range: 0.3,
            run: true,
        },
    );
    world.set_script_state(state);

    let mut crossed = false;
    for _ in 0..600 {
        tick += 1;
        let p4_snap = crate::step(&mut world, tick, &still, 8, StepReason::Authority);
        if p4_snap
            .entities
            .iter()
            .find(|e| e.id.0 == buddy_id)
            .is_some_and(|e| local_x(e.position) > 0.2)
        {
            crossed = true;
            break;
        }
    }

    // P5: a fresh world with the gate locked, and the companion queued to
    // open it (`Action::Door`) from 3.5 m away. In the second run the
    // gate's key is in the party's inventory.
    let p5 = |key: bool| -> Result<(LockedOpen, Option<bool>), String> {
        use crate::inventory::{Catalog, Item, ItemFacts, PARTY};
        let mut data = (**ground.module().ok_or("the ground has no module")?).clone();
        if let Some(Placement::Own(door)) = data.placements.get_mut(GATE as usize) {
            door.opens = Opens::Locked;
            door.lock = Some(crate::module::Lock {
                key: GATE_KEY.into(),
                auto_remove_key: true,
                ..door.lock.clone().unwrap_or_default()
            });
        }
        data.entry.position = spawn;
        data.entry.yaw = TURN_DEGREES;
        let far_start = floor_at([-3.5, 0.0]);
        data.placements.push(Placement::Own(ObjectData {
            template: "atton".into(),
            ..ObjectData::creature("atton", "atton", far_start, Sheet::commoner())
        }));
        let scripts = empty_lib().with_items(Catalog::new([ItemFacts::plain(GATE_KEY)]));
        let mut world2 = super::super::SimWorld::new(
            WorldConfig {
                wanderers: 0,
                ..WorldConfig::one_seat()
            },
            ground
                .clone()
                .with_module(data)
                .with_scripts(scripts)
                .with_nav(nav.clone()),
        )
        .map_err(|error| error.to_string())?;
        let mut t2 = 1u64;
        let s2 = crate::step(&mut world2, t2, &still, 8, StepReason::Authority);
        let p2_id = s2.body(Seat(0)).map(|e| e.id.0).unwrap_or(1);
        let find = |kind: ObjectKind| {
            (s2.entities.iter())
                .find(|e| matches!(e.kind, crate::Kind::Object(of, _) if of == kind))
                .map(|e| e.id.0)
        };
        let (atton_id, gate2_id) = find(ObjectKind::Creature)
            .zip(find(ObjectKind::Door))
            .ok_or("no companion or gate")?;
        {
            let mut creatures = world2
                .world
                .query::<(&super::super::Id, &mut super::super::Fighting)>();
            for (id, mut fighting) in creatures.iter_mut(&mut world2.world) {
                if id.0.0 == atton_id {
                    fighting.0.mind.leader = Some(Seat(0));
                }
            }
        }
        let mut st2 = world2.script_state().clone();
        st2.party.available.insert(
            0,
            Npc {
                template: "atton".into(),
                object: None,
                kept: None,
                template_data: None,
            },
        );
        st2.party.join(0, atton_id);
        st2.talk.conversations.push(Conversation {
            id: 1,
            dialog: "106atton".into(),
            owner: ObjectId(atton_id),
            pc: ObjectId(p2_id),
            asker: ObjectId(p2_id),
            partner: ObjectId::INVALID,
            entry: 0,
            speaker: ObjectId(atton_id),
            replies: Vec::new(),
            shown_ms: 0,
            until_ms: u64::MAX,
            auto: false,
            paused: true,
            marks: Default::default(),
            camera: 0,
            listener: ObjectId(p2_id),
            joined: Vec::new(),
            party: true,
            locked: true,
            asking: ObjectId::INVALID,
            ..crate::script::dialogue_probes::conversation()
        });
        if key {
            let item = Item {
                template: GATE_KEY.into(),
                holder: PARTY,
                slot: None,
                stack: 1,
                charges: 0,
                droppable: true,
                plot: false,
                identified: true,
                infinite: false,
                non_equippable: false,
                upgrades: 0,
                fitted: Vec::new(),
            };
            st2.items.insert(GATE_KEY_ID, item);
        }
        world2.set_script_state(st2);
        t2 += 1;
        let _ = crate::step(&mut world2, t2, &still, 8, StepReason::Authority);

        // `who` opens the gate (`Action::Door`), and the world steps on for
        // `P5_STEPS`.
        let start_x = local_x(far_start);
        let mut max_x = start_x;
        let mut opens = |who: u32| {
            let mut st2 = world2.script_state().clone();
            st2.actions.insert(
                who,
                vec![Queued {
                    action: ScriptAction::Door {
                        door: ObjectId(gate2_id),
                        open: true,
                    },
                    started_ms: None,
                }],
            );
            world2.set_script_state(st2);
            let (mut opened, mut locked) = (false, None);
            for _ in 0..P5_STEPS {
                t2 += 1;
                let snap = crate::step(&mut world2, t2, &still, 8, StepReason::Authority);
                let at = |id: u32| snap.entities.iter().find(|e| e.id.0 == id);
                if let Some(entity) = at(atton_id) {
                    max_x = max_x.max(local_x(entity.position));
                }
                let gate = at(gate2_id).and_then(|entity| entity.object);
                opened |= gate.is_some_and(|gate| gate.state != 0);
                locked = gate.map(|gate| gate.locked(Opens::Locked));
            }
            let state = world2.script_state();
            LockedOpen {
                moved_to_door: max_x > start_x + 1.0 && max_x < 0.0,
                opened,
                locked,
                queued: state.actions.get(&atton_id).map_or(0, Vec::len),
                opener: state.last.get(&(gate2_id, crate::script::last::OPENED)) == Some(&atton_id),
                keys: (state.items.held_by(PARTY))
                    .filter(|(_, item)| item.template == GATE_KEY)
                    .count(),
            }
        };
        let by_companion = opens(atton_id);
        // The gate then opens itself, though it is locked.
        let by_itself = (!key).then(|| opens(gate2_id).opened);
        Ok((by_companion, by_itself))
    };
    let ((shut, itself), (keyed, _)) = match p5(false).and_then(|shut| Ok((shut, p5(true)?))) {
        Ok(ran) => ran,
        Err(why) => return vec![("companion_door_walk_during_held", Err(why))],
    };
    let shut_ok = shut.moved_to_door
        && !shut.opened
        && shut.locked == Some(true)
        && shut.queued == 0
        && shut.opener
        && itself == Some(true);
    let keyed_ok = keyed.moved_to_door
        && keyed.opened
        && keyed.locked == Some(false)
        && keyed.queued == 0
        && keyed.keys == 0;

    vec![(
        "companion_door_walk_during_held",
        check(
            crossed && shut_ok && keyed_ok,
            format!(
                "crossed={crossed}, the locked gate without its key: {shut:?}, then opened by itself: {itself:?}, with its key: {keyed:?}"
            ),
        ),
    )]
}

/// The P5 probe's run: whether the companion walked to the locked gate
/// without crossing it, whether the gate opened, whether it was still
/// locked at the end, how many actions the companion still had queued,
/// whether the gate named the companion as its last opener, and how many of
/// the gate's keys are left in the party's inventory.
#[derive(Debug)]
struct LockedOpen {
    moved_to_door: bool,
    opened: bool,
    locked: Option<bool>,
    queued: usize,
    opener: bool,
    keys: usize,
}

/// The P5 probe's gate key, an item id no other item of the probe has, and
/// how long each opening runs (8 ms steps).
const GATE_KEY: &str = "probe_gate_key";
const GATE_KEY_ID: u32 = 0x7d00_0001;
const P5_STEPS: usize = 500;
