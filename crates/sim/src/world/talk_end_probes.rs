//! The probes of a conversation's end and a locked door's refusal (`kjk
//! sim probes "talk ends"`), on the proving ground, no install, as K1's
//! exe has them.
//!
//! Ends: creatures and a placeable, each telling the player its tag from
//! its end-of-conversation script (a creature's `ScriptEndDialogu`, a
//! placeable's `OnEndDialogue`): a bystander, a prop, a dead body, a party
//! member and the conversation's owner. A conversation the owner owns,
//! ended by its last reply or with nothing to say, runs every living one's,
//! the party member's too, in the area's order; a one-liner runs its
//! owner's only; one left (cut short) none.
//!
//! Doors: the ground's door, locked, with no key, opened by the player.
//! Its `OnFailToOpen` that unlocks and opens it (as the Endar Spire's do)
//! leaves the player told nothing and the door open; one that does
//! nothing tells the player it is locked.
//!
//! Owners lost: a party member's conversation goes on while its owner
//! lies knocked out (it gets up again) and after its death; one whose
//! owner is destroyed is cut short.

use super::{Fighting, Id, Object, SimWorld};
use crate::StepReason;
use crate::action::{Action, Verb};
use crate::combat::Sheet;
use crate::combat::fighter::{FighterSimExt as _, Life};
use crate::input::{Command, Seat, TickInput};
use crate::module::{ObjectData, ObjectKind, Opens, Placement};
use crate::notice::Notice;
use crate::probe::{Checks, check};
use crate::script::dialogue::{Pick, Start, answer};
use crate::script::dialogue_probes::talking;
use crate::snapshot::{Kind, Snapshot};
use fmt_odyssey::ncs::{Const, Op};
use script_ncs::probes::Asm;
use script_ncs::vm::ObjectId;
use std::collections::BTreeMap;

const MSEC: u32 = 8;
/// How long a pick may wait for its conversation's replies (steps): 8 s.
const ANSWER_STEPS: usize = 1000;

pub(super) const CATALOG: &str = r#"
// 0
void SendMessageToPC(object oPlayer, string szMessage);
// 1
object GetFirstPC();
// 2
string GetTag(object oObject);
// 3
void SetLocked(object oTarget, int bLocked);
// 4
void ActionOpenDoor(object oDoor);
// 5
void DestroyObject(object oDestroy, float fDelay=0.0f, int bNoFade = FALSE, float fDelayUntilFade = 0.0f, int nHideFeedback = 0);
"#;

/// What a hearer is besides its kind.
#[derive(Clone, Copy, PartialEq)]
enum Role {
    Living,
    /// Dead before the conversation: it hears nothing.
    Dead,
    /// In the party (`party::Party::join`).
    Party,
}

/// The hearers, in the area's order, the conversation's owner last.
const HEARERS: [(&str, ObjectKind, Role); 5] = [
    ("bystander", ObjectKind::Creature, Role::Living),
    ("prop", ObjectKind::Placeable, Role::Living),
    ("corpse", ObjectKind::Creature, Role::Dead),
    ("buddy", ObjectKind::Creature, Role::Party),
    ("owner", ObjectKind::Creature, Role::Living),
];

pub(super) fn call(routine: u16, args: u8) -> Op {
    Op::Action { routine, args }
}

/// `SendMessageToPC(GetFirstPC(), GetTag(OBJECT_SELF))`.
fn tells_tag() -> fmt_odyssey::ncs::Ncs {
    let mut asm = Asm::default();
    asm.op(Op::Const(Const::Object(0)))
        .op(call(2, 1))
        .op(call(1, 0))
        .op(call(0, 2))
        .op(Op::Retn);
    asm.build()
}

/// `SetLocked(OBJECT_SELF, FALSE); ActionOpenDoor(OBJECT_SELF)`.
fn opens_itself() -> fmt_odyssey::ncs::Ncs {
    let mut asm = Asm::default();
    asm.op(Op::Const(Const::Int(0)))
        .op(Op::Const(Const::Object(0)))
        .op(call(3, 2))
        .op(Op::Const(Const::Object(0)))
        .op(call(4, 1))
        .op(Op::Retn);
    asm.build()
}

/// `DestroyObject(OBJECT_SELF, 0.0, TRUE)`: at once, unfaded.
fn destroys_itself() -> fmt_odyssey::ncs::Ncs {
    let mut asm = Asm::default();
    asm.op(Op::Const(Const::Int(0)))
        .op(Op::Const(Const::Float(0.0)))
        .op(Op::Const(Const::Int(1)))
        .op(Op::Const(Const::Float(0.0)))
        .op(Op::Const(Const::Object(0)))
        .op(call(5, 5))
        .op(Op::Retn);
    asm.build()
}

fn library() -> crate::script::Library {
    let dialogues: BTreeMap<String, fmt_odyssey::dlg::Dlg> = [
        ("probe_talk", talking(2, "")),
        ("probe_one_liner", talking(0, "")),
        ("probe_delayed_one_liner", {
            let mut dlg = talking(0, "");
            dlg.entries[0].delay = Some(30);
            dlg
        }),
        ("probe_cutscene_one_liner", {
            let mut dlg = talking(0, "");
            dlg.animated_cut = true;
            dlg.camera_model = "cam".into();
            dlg.entries[0].text.strref = u32::MAX;
            dlg.entries[0].text.strings.clear();
            dlg.entries[0].delay = Some(1);
            dlg.replies[0].script.script = "probe_tell_tag".into();
            dlg
        }),
        ("probe_destroyed_talk", talking(2, "probe_destroy_self")),
        ("probe_nothing_to_say", {
            let mut dlg = talking(2, "");
            dlg.starts.clear();
            dlg
        }),
    ]
    .map(|(name, dlg)| (name.to_string(), dlg))
    .into();
    crate::probe::library(
        CATALOG,
        [
            ("probe_tell_tag", tells_tag()),
            ("probe_open_self", opens_itself()),
            ("probe_destroy_self", destroys_itself()),
            ("probe_nothing", {
                let mut asm = Asm::default();
                asm.op(Op::Retn);
                asm.build()
            }),
        ],
    )
    .with_dialogues(dialogues, BTreeMap::new())
}

/// The proving ground's entry moved by `dx`, `dy`.
pub(super) fn by_entry(dx: f32, dy: f32) -> [f32; 3] {
    let [x, y, z] = crate::determinism::proving_ground()
        .module()
        .map_or([0.0; 3], |module| module.entry.position);
    [x + dx, y + dy, z]
}

/// A world on the proving ground with `placed` added, `scripts` its
/// library, and its door's `OnFailToOpen` `door_fails` (locked, no key) if
/// any: the world and the first placed one's index.
pub(super) fn world_with(
    placed: Vec<ObjectData>,
    door_fails: Option<&str>,
    scripts: crate::script::Library,
) -> Result<(SimWorld, u32), String> {
    let ground = crate::determinism::proving_ground();
    let mut data = (**ground.module().ok_or("the ground has no module")?).clone();
    if let Some(script) = door_fails {
        let Some(Placement::Own(gate)) = data.placements.first_mut() else {
            return Err("the ground's first object is not its door".into());
        };
        gate.opens = Opens::Locked;
        gate.scripts = vec![("OnFailToOpen".into(), script.into())];
    }
    let first = data.placements.len() as u32;
    data.placements
        .extend(placed.into_iter().map(Placement::Own));
    let level = ground.with_module(data).with_scripts(scripts);
    let world =
        SimWorld::new(crate::WorldConfig::one_seat(), level).map_err(|error| error.to_string())?;
    Ok((world, first))
}

pub(super) fn id_of(world: &mut SimWorld, index: u32) -> Result<u32, String> {
    world
        .world
        .query::<(&Id, &Object)>()
        .iter(&world.world)
        .find(|(_, object)| object.index == index)
        .map(|(id, _)| id.0.0)
        .ok_or(format!("object {index} not placed"))
}

pub(super) fn step(world: &mut SimWorld, tick: u64, input: &TickInput) -> Snapshot {
    crate::step(world, tick, input, MSEC, StepReason::Authority)
}

/// Whether the first conversation's replies are up (`Conversation::offers`:
/// an answer counts from then, as the UI sends one).
pub(super) fn offered(snapshot: &Snapshot) -> bool {
    snapshot
        .talk
        .conversations
        .first()
        .is_some_and(|c| c.offers())
}

/// The seat's command answering `pick`.
pub(super) fn picking(pick: Pick) -> TickInput {
    let mut input = TickInput::default();
    input.insert(
        Seat(0),
        Command {
            reply: answer(0, pick),
            ..Command::default()
        },
    );
    input
}

/// What the player was told (`Notice::Said`), in order.
pub(super) fn told(world: &mut SimWorld, into: &mut Vec<String>) {
    into.extend(
        world
            .take_notices()
            .into_iter()
            .filter_map(|(_, notice)| match notice {
                Notice::Said(words) => Some(words),
                _ => None,
            }),
    );
}

/// How a conversation is brought to its end.
#[derive(Clone, Copy)]
enum Ending {
    /// Its last reply ("Goodbye.") taken.
    Reply,
    /// Left: cut short.
    Leave,
    /// A one-liner, ended as it is spoken.
    OneLiner,
    /// A one-liner whose spoken entry has a delay (TSL's `controls`).
    DelayedOneLiner,
    /// No entry to start from: it ends as it starts.
    NothingToSay,
}

/// The hearers placed, the owner's conversation started and ended by
/// `ending`: the tags their end scripts told, in order.
fn ends(ending: Ending) -> Result<Vec<String>, String> {
    let placed = HEARERS
        .iter()
        .enumerate()
        .map(|(n, &(tag, kind, _))| {
            let at = by_entry(1.5, n as f32 - 1.0);
            let hook = match kind {
                ObjectKind::Placeable => "OnEndDialogue",
                _ => "ScriptEndDialogu",
            };
            let base = match kind {
                ObjectKind::Placeable => ObjectData {
                    kind,
                    tag: tag.into(),
                    ..ObjectData::unknown(tag, at, 0.0)
                },
                _ => ObjectData::creature(tag, tag, at, Sheet::commoner()),
            };
            ObjectData {
                scripts: vec![(hook.into(), "probe_tell_tag".into())],
                ..base
            }
        })
        .collect();
    let (mut world, first) = world_with(placed, None, library())?;
    let mut state = world.script_state().clone();
    for (n, &(tag, _, role)) in (first..).zip(&HEARERS) {
        let id = id_of(&mut world, n)?;
        match role {
            Role::Living => {}
            Role::Dead => {
                let mut fighters = world.world.query::<(&Id, &mut Fighting)>();
                for (own, mut fighting) in fighters.iter_mut(&mut world.world) {
                    if own.0.0 == id {
                        fighting.0.hp = 0;
                        fighting.0.life = Life::Dead;
                    }
                }
            }
            Role::Party => {
                let slot = crate::script::party::Npc {
                    template: tag.into(),
                    object: None,
                    kept: None,
                    template_data: None,
                };
                state.party.available.insert(0, slot);
                if !state.party.join(0, id) {
                    return Err(format!("{tag} did not join"));
                }
            }
        }
    }
    world.set_script_state(state);
    let owner = id_of(&mut world, first + HEARERS.len() as u32 - 1)?;
    let mut tick = 1;
    let player = step(&mut world, tick, &TickInput::default())
        .body(Seat(0))
        .map(|entity| entity.id.0)
        .ok_or("no player")?;
    let dialog = match ending {
        Ending::OneLiner => "probe_one_liner",
        Ending::DelayedOneLiner => "probe_delayed_one_liner",
        Ending::NothingToSay => "probe_nothing_to_say",
        Ending::Reply | Ending::Leave => "probe_talk",
    };
    let mut state = world.script_state().clone();
    state.talk.asked.push(Start {
        owner: ObjectId(owner),
        pc: ObjectId(player),
        asker: ObjectId(player),
        partner: ObjectId::INVALID,
        dialog: dialog.into(),
        bark: false,
        cue: None,
        after_talk: None,
    });
    world.set_script_state(state);
    let mut said = Vec::new();
    // A seat's first answer byte only starts its count: a still one first.
    let mut still = TickInput::default();
    still.insert(Seat(0), Command::default());
    tick += 1;
    step(&mut world, tick, &still);
    told(&mut world, &mut said);
    let pick = match ending {
        Ending::Reply => Some(Pick::Reply(1)),
        Ending::Leave => Some(Pick::Leave),
        Ending::OneLiner | Ending::DelayedOneLiner | Ending::NothingToSay => None,
    };
    // The pick sent once the replies are up (the line played), held (one
    // answer, however many steps carry it) until it is taken; a leave at
    // once.
    let mut up = false;
    for _ in 0..ANSWER_STEPS {
        tick += 1;
        let input = match pick {
            Some(pick) if up || pick == Pick::Leave => picking(pick),
            _ => still.clone(),
        };
        let snapshot = step(&mut world, tick, &input);
        told(&mut world, &mut said);
        if snapshot.talk.conversations.is_empty() {
            return Ok(said);
        }
        up |= offered(&snapshot);
    }
    Err(format!(
        "the conversation did not end: {:?}; told {said:?}",
        world.snapshot().talk.conversations
    ))
}

/// How the owner of a conversation is lost while it plays.
#[derive(Clone, Copy)]
enum Lost {
    /// A party member knocked out (`Fighter::fall`): it gets up again.
    KnockedOut,
    /// Dead for good.
    Dead,
    /// Not of the party, destroyed by its first line's script
    /// (`DestroyObject(OBJECT_SELF)`, as TSL's `a_next_scene` takes VisasCut).
    Destroyed,
}

/// A dead creature with a conversation queued for it to start
/// (`ActionStartConversation`) starts it, though the dead act on nothing
/// else: TSL's Visquis, dead, starts Kreia's scene (`a_start_kreend`).
/// Whether the conversation began, and whether a walk queued after it was
/// left waiting.
fn dead_starts_its_conversation() -> Result<(bool, bool), String> {
    use crate::script::actions::{Action as Queue, Queued};
    let at = by_entry(1.5, 0.0);
    let placed = vec![ObjectData::creature(
        "buddy",
        "buddy",
        at,
        Sheet::commoner(),
    )];
    let (mut world, first) = world_with(placed, None, library())?;
    let owner = id_of(&mut world, first)?;
    let mut tick = 1;
    let player = step(&mut world, tick, &TickInput::default())
        .body(Seat(0))
        .map(|entity| entity.id.0)
        .ok_or("no player")?;
    let mut fighters = world.world.query::<(&Id, &mut Fighting)>();
    for (own, mut fighting) in fighters.iter_mut(&mut world.world) {
        if own.0.0 == owner {
            fighting.0.hp = 0;
            fighting.0.life = Life::Dead;
        }
    }
    let mut state = world.script_state().clone();
    let queued = |action| Queued {
        action,
        started_ms: None,
    };
    state.actions.insert(
        owner,
        vec![
            queued(Queue::Converse {
                with: ObjectId(player),
                dialog: "probe_talk".into(),
                asker: None,
                cue: None,
                after_talk: None,
            }),
            queued(Queue::Wait { ms: 1000 }),
        ],
    );
    world.set_script_state(state);
    let mut still = TickInput::default();
    still.insert(Seat(0), Command::default());
    let mut began = false;
    for _ in 0..5 {
        tick += 1;
        began |= !step(&mut world, tick, &still).talk.conversations.is_empty();
    }
    let waiting = world
        .script_state()
        .actions
        .get(&owner)
        .is_some_and(|queue| queue.iter().any(|q| matches!(q.action, Queue::Wait { .. })));
    Ok((began, waiting))
}

/// A party member's conversation with the player (TSL's Atton starting
/// Peragus' escape), its owner `lost` as its first line plays; then its
/// last reply taken: whether it was still under way after the fall, and
/// whether it ended cut short.
fn owner_lost(lost: Lost) -> Result<(bool, bool), String> {
    let at = by_entry(1.5, 0.0);
    let placed = vec![ObjectData::creature(
        "buddy",
        "buddy",
        at,
        Sheet::commoner(),
    )];
    let (mut world, first) = world_with(placed, None, library())?;
    let owner = id_of(&mut world, first)?;
    let dialog = match lost {
        Lost::Destroyed => "probe_destroyed_talk",
        Lost::KnockedOut | Lost::Dead => {
            let mut state = world.script_state().clone();
            let slot = crate::script::party::Npc {
                template: "buddy".into(),
                object: None,
                kept: None,
                template_data: None,
            };
            state.party.available.insert(0, slot);
            if !state.party.join(0, owner) {
                return Err("buddy did not join".into());
            }
            world.set_script_state(state);
            "probe_talk"
        }
    };
    let mut tick = 1;
    let player = step(&mut world, tick, &TickInput::default())
        .body(Seat(0))
        .map(|entity| entity.id.0)
        .ok_or("no player")?;
    let mut state = world.script_state().clone();
    state.talk.asked.push(Start {
        owner: ObjectId(owner),
        pc: ObjectId(player),
        asker: ObjectId(player),
        partner: ObjectId::INVALID,
        dialog: dialog.into(),
        bark: false,
        cue: None,
        after_talk: None,
    });
    world.set_script_state(state);
    let mut still = TickInput::default();
    still.insert(Seat(0), Command::default());
    tick += 1;
    let started = step(&mut world, tick, &still);
    let Some(id) = started.talk.conversations.first().map(|c| c.id) else {
        return Err("the conversation did not start".into());
    };
    let now = started.time_ms;
    let mut fighters = world.world.query::<(&Id, &mut Fighting)>();
    for (own, mut fighting) in fighters.iter_mut(&mut world.world) {
        if own.0.0 == owner {
            // The party's to the world too: a companion of the player's.
            fighting.0.mind = crate::combat::ai::Mind::companion(Seat(0));
            match lost {
                Lost::KnockedOut => fighting.0.fall(now),
                Lost::Dead => {
                    fighting.0.hp = 0;
                    fighting.0.life = Life::Dead;
                }
                Lost::Destroyed => {}
            }
        }
    }
    for _ in 0..10 {
        tick += 1;
        step(&mut world, tick, &still);
    }
    let on = world
        .snapshot()
        .talk
        .conversations
        .iter()
        .any(|c| c.id == id);
    let mut up = offered(&world.snapshot());
    for _ in 0..ANSWER_STEPS {
        tick += 1;
        let input = if up {
            picking(Pick::Reply(1))
        } else {
            still.clone()
        };
        let snapshot = step(&mut world, tick, &input);
        if snapshot.talk.conversations.is_empty() {
            break;
        }
        up |= offered(&snapshot);
    }
    let ended = |aborted: bool| {
        world.script_report().talk.iter().any(|line| {
            matches!(line, crate::script::dialogue::Line::Ended { id: of, aborted: cut, .. }
                if *of == id && *cut == aborted)
        })
    };
    match (ended(false), ended(true)) {
        (_, true) => Ok((on, true)),
        (true, false) => Ok((on, false)),
        _ => Err(format!(
            "the conversation did not end: {:?}",
            world.snapshot().talk.conversations
        )),
    }
}

/// The door locked with `fails` its `OnFailToOpen`, the player opening it
/// from a step before it: whether it was told it is locked, and whether
/// the door stands open after.
fn refused(fails: &str) -> Result<(bool, bool), String> {
    let (mut world, _) = world_with(Vec::new(), Some(fails), library())?;
    let near = crate::determinism::ground_point(-1.2, 0.0, 0.0);
    let mut players = world.world.query::<(&super::Avatar, &mut super::Player)>();
    for (_, mut player) in players.iter_mut(&mut world.world) {
        player.0.origin[0] = near[0] / collision::UNIT;
        player.0.origin[1] = near[1] / collision::UNIT;
    }
    let mut input = TickInput::default();
    input.act(
        Seat(0),
        Action::Use {
            object: 0,
            verb: Verb::Open,
        },
    );
    let locked_line = Notice::Line(super::locks::lines::LOCKED);
    let mut locked = false;
    let mut last = step(&mut world, 1, &input);
    for tick in 1..=60 {
        locked |= world
            .take_notices()
            .iter()
            .any(|(seat, notice)| *seat == Seat(0) && *notice == locked_line);
        last = step(&mut world, tick + 1, &TickInput::default());
    }
    let open = last
        .entities
        .iter()
        .find(|entity| entity.kind == Kind::Object(ObjectKind::Door, 0))
        .and_then(|entity| entity.object)
        .is_some_and(|object| object.state != 0);
    Ok((locked, open))
}

/// A one-entry cutscene with a silent entry (`delay = 1s`) and a silent
/// leaf reply whose script runs only once the entry finishes: it enters
/// full conversation mode (`conversations.len() == 1`) rather than barking
/// and firing the leaf reply on step 1.
fn cutscene_one_liner_waits() -> Result<(bool, bool, usize, Vec<String>), String> {
    let owner = ObjectData::creature("owner", "owner", by_entry(1.5, 0.0), Sheet::commoner());
    let (mut world, first) = world_with(vec![owner], None, library())?;
    let owner = id_of(&mut world, first)?;
    let mut tick = 1;
    let player = step(&mut world, tick, &TickInput::default())
        .body(Seat(0))
        .map(|entity| entity.id.0)
        .ok_or("no player")?;
    let mut state = world.script_state().clone();
    state.talk.asked.push(Start {
        owner: ObjectId(owner),
        pc: ObjectId(player),
        asker: ObjectId(player),
        partner: ObjectId::INVALID,
        dialog: "probe_cutscene_one_liner".into(),
        bark: false,
        cue: None,
        after_talk: None,
    });
    world.set_script_state(state);
    let mut still = TickInput::default();
    still.insert(Seat(0), Command::default());
    tick += 1;
    let at_start = step(&mut world, tick, &still);
    let mut said = Vec::new();
    told(&mut world, &mut said);
    let started_conv = at_start.talk.conversations.len() == 1 && at_start.talk.barks.is_empty();
    let ran_at_start = !said.is_empty();
    for step_n in 1..=ANSWER_STEPS {
        tick += 1;
        let snapshot = step(&mut world, tick, &still);
        told(&mut world, &mut said);
        if snapshot.talk.conversations.is_empty() {
            return Ok((started_conv, ran_at_start, step_n, said));
        }
    }
    Err(format!("the cutscene one-liner did not end; told {said:?}"))
}

/// An open locked door told to close while an actor is queued to walk through
/// it waits until the actor has cleared it (`a_102exitrun` closing `TO102PER`
/// in the same step the PC walks through).
fn door_waits_for_actor_walking_through() -> Result<(bool, bool), String> {
    use crate::script::actions::{Action as Queue, Queued, Target};
    let near = crate::determinism::ground_point(-2.5, 0.0, 0.0);
    let far = crate::determinism::ground_point(2.5, 0.0, 0.0);
    let ground = crate::determinism::proving_ground();
    let mut data = (**ground.module().ok_or("the ground has no module")?).clone();
    let Some(Placement::Own(gate)) = data.placements.first_mut() else {
        return Err("the ground's first object is not its door".into());
    };
    gate.opens = Opens::Locked;
    gate.state = 1;
    let first = data.placements.len() as u32;
    data.placements.push(Placement::Own(ObjectData::creature(
        "walker",
        "walker",
        near,
        Sheet::commoner(),
    )));
    let mut nav = crate::world::uses::probes::floor_nav(&[[-7.5, -0.5], [-0.5, 0.5], [0.5, 7.5]]);
    if let Some(level) = ground.collision().level() {
        nav.mark(level);
    }
    let library = library().with_move_rates(crate::script::MoveRates {
        player: Some((1.6, 4.0)),
        default: Some((1.6, 4.0)),
    });
    let level = ground.with_module(data).with_scripts(library).with_nav(nav);
    let mut world =
        SimWorld::new(crate::WorldConfig::one_seat(), level).map_err(|error| error.to_string())?;
    let gate_id = id_of(&mut world, 0)?;
    let walker = id_of(&mut world, first)?;
    let mut state = world.script_state().clone();
    state.actions.insert(
        walker,
        vec![Queued {
            action: Queue::Move {
                to: Target::Point(far, 0.0),
                run: true,
                range: 0.2,
                force_ms: None,
            },
            started_ms: None,
        }],
    );
    state.actions.insert(
        gate_id,
        vec![Queued {
            action: Queue::Door {
                door: ObjectId(gate_id),
                open: false,
            },
            started_ms: None,
        }],
    );
    world.set_script_state(state);
    let mut last = world.snapshot();
    for tick in 1..=ANSWER_STEPS as u64 {
        last = step(&mut world, tick, &TickInput::default());
        let open = last
            .entities
            .iter()
            .find(|entity| entity.kind == Kind::Object(ObjectKind::Door, 0))
            .and_then(|entity| entity.object)
            .is_some_and(|object| object.state != 0);
        let at = last
            .entities
            .iter()
            .find(|entity| entity.id.0 == walker)
            .map(|entity| entity.position);
        let past_door = at.is_some_and(|p| crate::math::flat_distance(p, far) <= 1.0);
        if past_door && !open {
            return Ok((true, true));
        }
    }
    let open = last
        .entities
        .iter()
        .find(|entity| entity.kind == Kind::Object(ObjectKind::Door, 0))
        .and_then(|entity| entity.object)
        .is_some_and(|object| object.state != 0);
    let at = last
        .entities
        .iter()
        .find(|entity| entity.id.0 == walker)
        .map(|entity| entity.position);
    Ok((
        at.is_some_and(|p| crate::math::flat_distance(p, far) <= 1.0),
        !open,
    ))
}

/// An unforced `ActionMoveToObject` stunned longer than the stall threshold
/// pauses its stall clock and resumes walking once the stun wears off.
fn move_to_object_waits_out_stun() -> Result<bool, String> {
    use crate::script::actions::{Action as Queue, Queued, Target};
    let near = crate::determinism::ground_point(-4.5, 0.0, 0.0);
    let far = crate::determinism::ground_point(-1.5, 0.0, 0.0);
    let ground = crate::determinism::proving_ground();
    let mut data = (**ground.module().ok_or("the ground has no module")?).clone();
    let first = data.placements.len() as u32;
    data.placements.extend(
        [
            ObjectData::creature("walker", "walker", near, Sheet::commoner()),
            ObjectData {
                kind: ObjectKind::Placeable,
                tag: "post".into(),
                ..ObjectData::unknown("post", far, 0.0)
            },
        ]
        .map(Placement::Own),
    );
    let nav = crate::world::uses::probes::floor_nav(&[[-7.5, -0.5]]);
    let library = library().with_move_rates(crate::script::MoveRates {
        player: Some((1.6, 4.0)),
        default: Some((1.6, 4.0)),
    });
    let level = ground.with_module(data).with_scripts(library).with_nav(nav);
    let mut world =
        SimWorld::new(crate::WorldConfig::one_seat(), level).map_err(|error| error.to_string())?;
    let walker = id_of(&mut world, first)?;
    let post = id_of(&mut world, first + 1)?;
    let mut state = world.script_state().clone();
    state.actions.insert(
        walker,
        vec![Queued {
            action: Queue::Move {
                to: Target::Object(ObjectId(post)),
                run: true,
                range: 0.5,
                force_ms: None,
            },
            started_ms: None,
        }],
    );
    world.set_script_state(state);
    let first_snap = step(&mut world, 1, &TickInput::default());
    let stun_ms = crate::walk::STALL_MS * u64::from(crate::script::STUCK_STALLS) + 1000;
    let mut fighters = world.world.query::<(&Id, &mut Fighting)>();
    for (id, mut fighting) in fighters.iter_mut(&mut world.world) {
        if id.0.0 == walker {
            fighting.0.force.stunned_until = first_snap.time_ms + stun_ms;
        }
    }
    for tick in 2..=(ANSWER_STEPS * 3) as u64 {
        let snapshot = step(&mut world, tick, &TickInput::default());
        let at = snapshot
            .entities
            .iter()
            .find(|entity| entity.id.0 == walker)
            .map(|entity| entity.position);
        if at.is_some_and(|p| crate::math::flat_distance(p, far) <= 1.0) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Who stands in the way of `move_after_body_bump`'s walker.
#[derive(Clone, Copy)]
enum Blocker {
    /// The player's own character, once: the walk is taken up again.
    Player,
    /// A creature standing still, on every step: the move is given up.
    StillCreature,
}

/// An unforced `ActionMoveToObject` whose walker gave up only on bumping into
/// `blocker`: whether the walker reached its object, and whether its move
/// ended (its queue empty) short of it.
fn move_after_body_bump(blocker: Blocker) -> Result<(bool, bool), String> {
    use crate::script::actions::{Action as Queue, Queued, Target};
    let near = crate::determinism::ground_point(-4.5, 0.0, 0.0);
    let far = crate::determinism::ground_point(-1.5, 0.0, 0.0);
    let aside = crate::determinism::ground_point(-6.5, 0.0, 0.0);
    let ground = crate::determinism::proving_ground();
    let mut data = (**ground.module().ok_or("the ground has no module")?).clone();
    let first = data.placements.len() as u32;
    data.placements.extend(
        [
            ObjectData::creature("walker", "walker", near, Sheet::commoner()),
            ObjectData {
                kind: ObjectKind::Placeable,
                tag: "post".into(),
                ..ObjectData::unknown("post", far, 0.0)
            },
            ObjectData::creature("statue", "statue", aside, Sheet::commoner()),
        ]
        .map(Placement::Own),
    );
    let nav = crate::world::uses::probes::floor_nav(&[[-7.5, -0.5]]);
    let library = library().with_move_rates(crate::script::MoveRates {
        player: Some((1.6, 4.0)),
        default: Some((1.6, 4.0)),
    });
    let level = ground.with_module(data).with_scripts(library).with_nav(nav);
    let mut world =
        SimWorld::new(crate::WorldConfig::one_seat(), level).map_err(|error| error.to_string())?;
    let walker = id_of(&mut world, first)?;
    let post = id_of(&mut world, first + 1)?;
    let mut state = world.script_state().clone();
    state.actions.insert(
        walker,
        vec![Queued {
            action: Queue::Move {
                to: Target::Object(ObjectId(post)),
                run: true,
                range: 0.5,
                force_ms: None,
            },
            started_ms: None,
        }],
    );
    world.set_script_state(state);
    let body = match blocker {
        Blocker::Player => world
            .world
            .query::<(&Id, &super::Avatar)>()
            .iter(&world.world)
            .map(|(id, _)| id.0)
            .next()
            .ok_or("the ground has no player")?,
        Blocker::StillCreature => crate::snapshot::SimId(id_of(&mut world, first + 2)?),
    };
    let mut bumped = false;
    for tick in 1..=(ANSWER_STEPS * 2) as u64 {
        let snapshot = step(&mut world, tick, &TickInput::default());
        let again = matches!(blocker, Blocker::StillCreature) || !bumped;
        if again && snapshot.time_ms >= 600 {
            let mut fighters = world.world.query::<(&Id, &mut Fighting)>();
            for (id, mut fighting) in fighters.iter_mut(&mut world.world) {
                if id.0.0 == walker
                    && let Some(w) = fighting.0.mind.walker.as_mut()
                {
                    w.bumps = crate::script::STUCK_STALLS;
                    w.bumped = Some((body, [0.0, 0.0]));
                    bumped = true;
                }
            }
        }
        let at = snapshot
            .entities
            .iter()
            .find(|entity| entity.id.0 == walker)
            .map(|entity| entity.position);
        if bumped && at.is_some_and(|p| crate::math::flat_distance(p, far) <= 1.0) {
            return Ok((true, false));
        }
        let ended =
            (world.script_state().actions.get(&walker)).is_none_or(|queue| queue.is_empty());
        if bumped && ended {
            return Ok((false, true));
        }
    }
    Ok((false, false))
}

pub fn probes() -> Checks {
    let all: Vec<String> = HEARERS
        .iter()
        .filter(|(.., role)| *role != Role::Dead)
        .map(|(tag, ..)| tag.to_string())
        .collect();
    let ended = |ending, want: &[String], what: &str| match ends(ending) {
        Ok(said) => check(said == want, format!("{what}: told {said:?}")),
        Err(why) => Err(why),
    };
    let opened = refused("probe_open_self");
    let shut = refused("probe_nothing");
    vec![
        (
            "end_heard_by_the_area",
            ended(Ending::Reply, &all, "ended by its last reply"),
        ),
        (
            "nothing_to_say_heard_by_the_area",
            ended(Ending::NothingToSay, &all, "nothing to say"),
        ),
        (
            "one_liner_end_heard_by_its_owner",
            ended(Ending::OneLiner, &["owner".to_string()], "a one-liner"),
        ),
        (
            "delayed_one_liner_end_heard_by_its_owner",
            ended(
                Ending::DelayedOneLiner,
                &["owner".to_string()],
                "a one-liner with a delay",
            ),
        ),
        (
            "cut_short_end_heard_by_none",
            ended(Ending::Leave, &[], "left"),
        ),
        (
            "owner_knocked_out_talks_on",
            match owner_lost(Lost::KnockedOut) {
                Ok((on, cut)) => check(
                    on && !cut,
                    format!("under way after the fall {on}, cut short {cut}"),
                ),
                Err(why) => Err(why),
            },
        ),
        // The conversation is its owner's object's: TSL's exe keeps it on the
        // owner (`CSWSObject::StartDialog` sets it there, the main loop runs
        // the owner's `UpdateDialog`). A dead owner is still there, so
        // `miraend` goes on past the death its own first line's script deals
        // (`a_305end_setup0`, Visquis).
        (
            "owner_dead_talks_on",
            match owner_lost(Lost::Dead) {
                Ok((on, cut)) => check(
                    on && !cut,
                    format!("under way after the death {on}, cut short {cut}"),
                ),
                Err(why) => Err(why),
            },
        ),
        // A destroyed one is not: `DestroyObject`'s event deletes the creature
        // at once, whatever it is doing (`CSWSCreature::EventHandler` asks only
        // that it is destroyable and not the player's or the party's), and
        // its destructor the conversation with it. So Visas's joining talk
        // ends at the Handmaiden's line, whose `a_next_scene` takes VisasCut.
        (
            "owner_destroyed_cut_short",
            match owner_lost(Lost::Destroyed) {
                Ok((on, cut)) => check(
                    !on && cut,
                    format!("under way after the destruction {on}, cut short {cut}"),
                ),
                Err(why) => Err(why),
            },
        ),
        (
            "dead_starts_its_conversation",
            match dead_starts_its_conversation() {
                Ok((began, waiting)) => check(
                    began && waiting,
                    format!("the conversation began {began}, the walk after it waits {waiting}"),
                ),
                Err(why) => Err(why),
            },
        ),
        (
            "cutscene_one_liner_waits_for_line",
            match cutscene_one_liner_waits() {
                Ok((started, immediate, steps, said)) => check(
                    started && !immediate && steps >= 100 && said == ["owner".to_string()],
                    format!(
                        "started conv {started}, ran at start {immediate}, steps {steps}, said {said:?}"
                    ),
                ),
                Err(why) => Err(why),
            },
        ),
        (
            "door_opening_itself_says_nothing",
            match opened {
                Ok((locked, open)) => check(
                    !locked && open,
                    format!("told it is locked {locked}, open after {open}"),
                ),
                Err(why) => Err(why),
            },
        ),
        (
            "door_staying_locked_says_so",
            match shut {
                Ok((locked, open)) => check(
                    locked && !open,
                    format!("told it is locked {locked}, open after {open}"),
                ),
                Err(why) => Err(why),
            },
        ),
        (
            "door_waits_for_actor_walking_through",
            match door_waits_for_actor_walking_through() {
                Ok((reached, closed)) => check(
                    reached && closed,
                    format!("actor reached far side {reached}, door closed after {closed}"),
                ),
                Err(why) => Err(why),
            },
        ),
        (
            "move_to_object_waits_out_stun",
            match move_to_object_waits_out_stun() {
                Ok(reached) => check(
                    reached,
                    format!("walker reached target after stun: {reached}"),
                ),
                Err(why) => Err(why),
            },
        ),
    ]
    .into_iter()
    .chain(
        [
            ("move_to_object_retries_after_body_bump", Blocker::Player, (true, false)),
            ("move_to_object_gives_up_on_still_body", Blocker::StillCreature, (false, true)),
        ]
        .map(|(name, blocker, want)| {
            let result = move_after_body_bump(blocker).and_then(|(reached, ended)| {
                check(
                    (reached, ended) == want,
                    format!("walker reached its object {reached}, move ended short {ended}"),
                )
            });
            (name, result)
        }),
    )
    .collect()
}

/// Checks chained `ActionStartConversation` from ending conversations:
/// 1. `AssignCommand` inside a silent terminal Entry chains into a second
///    conversation once the first ends.
/// 2. `DelayCommand` inside a terminal Entry whose action fires while the
///    first conversation still holds the world also chains once it ends.
/// 3. An unrelated script calling `ActionStartConversation` while a
///    conversation holds the world is still refused.
pub fn chained_probes() -> Checks {
    use fmt_odyssey::dlg::Dlg;
    use fmt_odyssey::gff::{GffField, GffStruct, GffValue, LocString};

    let floor_at = |[x, y]: [f32; 2]| crate::determinism::ground_point(x, y, 0.0);
    let catalog = r#"
// 0
void SendMessageToPC(object oPlayer, string szMessage);
// 1
object GetFirstPC();
// 2
object GetObjectByTag(string sTag, int nNth=0);
// 3
void ActionStartConversation(object oObjectToConverse, string sDialogResRef = "", int bPrivateConversation = FALSE, int nConversationType = 0, int bIgnoreStartRange = FALSE, string sNameObjectToIgnore1 = "", string sNameObjectToIgnore2 = "", string sNameObjectToIgnore3 = "", string sNameObjectToIgnore4 = "", string sNameObjectToIgnore5 = "", string sNameObjectToIgnore6 = "", int bUseLeader = FALSE, int nBarkX = -1, int nBarkY = -1, int bDontClearAllActions = 0);
// 4
void AssignCommand(object oActionSubject, action aActionToAssign);
// 5
void DelayCommand(float fSeconds, action aActionToDelay);
"#;

    let dlg_of = |text: &[u8], script: &[u8]| {
        let mut fields = vec![GffField {
            label: b"Script".to_vec(),
            value: GffValue::ResRef(script.to_vec()),
        }];
        if !text.is_empty() {
            fields.push(GffField {
                label: b"Text".to_vec(),
                value: GffValue::LocString(LocString {
                    strref: u32::MAX,
                    strings: vec![(0, text.to_vec())],
                }),
            });
        }
        Dlg::read(&GffStruct {
            id: 0,
            fields: vec![
                GffField {
                    label: b"StartingList".to_vec(),
                    value: GffValue::List(vec![GffStruct {
                        id: 0,
                        fields: vec![GffField {
                            label: b"Index".to_vec(),
                            value: GffValue::Dword(0),
                        }],
                    }]),
                },
                GffField {
                    label: b"EntryList".to_vec(),
                    value: GffValue::List(vec![GffStruct { id: 0, fields }]),
                },
            ],
        })
    };

    let push_converse = |asm: &mut Asm, dlg_name: &[u8]| {
        asm.op(Op::Const(Const::Int(0)))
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
            .op(Op::Const(Const::String(dlg_name.to_vec())))
            .op(Op::Action {
                routine: 1,
                args: 0,
            })
            .op(Op::Action {
                routine: 3,
                args: 15,
            });
    };

    let mut second_asm = Asm::default();
    second_asm
        .op(Op::Const(Const::String(b"second_started".to_vec())))
        .op(Op::Action {
            routine: 1,
            args: 0,
        })
        .op(Op::Action {
            routine: 0,
            args: 2,
        })
        .op(Op::Retn);

    let mut assign_asm = Asm::default();
    assign_asm
        .op(Op::StoreState { bp: 0, sp: 0 })
        .to(Op::Jmp, "assign");
    push_converse(&mut assign_asm, b"second");
    assign_asm
        .op(Op::Retn)
        .label("assign")
        .op(Op::Const(Const::Int(0)))
        .op(Op::Const(Const::String(b"npc2".to_vec())))
        .op(Op::Action {
            routine: 2,
            args: 2,
        })
        .op(Op::Action {
            routine: 4,
            args: 2,
        })
        .op(Op::Retn);

    let mut delay_asm = Asm::default();
    delay_asm
        .op(Op::StoreState { bp: 0, sp: 0 })
        .to(Op::Jmp, "delay");
    push_converse(&mut delay_asm, b"second");
    delay_asm
        .op(Op::Retn)
        .label("delay")
        .op(Op::Const(Const::Float(0.1)))
        .op(Op::Action {
            routine: 5,
            args: 2,
        })
        .op(Op::Retn);

    let mut self_delay_asm = Asm::default();
    self_delay_asm
        .op(Op::StoreState { bp: 0, sp: 0 })
        .to(Op::Jmp, "self_delay");
    push_converse(&mut self_delay_asm, b"self_loop");
    self_delay_asm
        .op(Op::Retn)
        .label("self_delay")
        .op(Op::Const(Const::Float(0.2)))
        .op(Op::Action {
            routine: 5,
            args: 2,
        })
        .op(Op::Retn);

    let mut unrelated_asm = Asm::default();
    push_converse(&mut unrelated_asm, b"second");
    unrelated_asm.op(Op::Retn);

    // Non-terminal Entry 0 (`Delay = 0.5`) schedules a delayed restart of the
    // same conversation (`self_loop`) while advancing via silent Reply 0 to
    // Entry 1 with a player reply (`Reply 1`), as `153har` `attonpre.dlg` does.
    let self_loop_dlg = Dlg::read(&GffStruct {
        id: 0,
        fields: vec![
            GffField {
                label: b"StartingList".to_vec(),
                value: GffValue::List(vec![GffStruct {
                    id: 0,
                    fields: vec![GffField {
                        label: b"Index".to_vec(),
                        value: GffValue::Dword(0),
                    }],
                }]),
            },
            GffField {
                label: b"EntryList".to_vec(),
                value: GffValue::List(vec![
                    GffStruct {
                        id: 0,
                        fields: vec![
                            GffField {
                                label: b"Script".to_vec(),
                                value: GffValue::ResRef(b"probe_self_delay".to_vec()),
                            },
                            GffField {
                                label: b"Delay".to_vec(),
                                value: GffValue::Dword(0),
                            },
                            GffField {
                                label: b"Text".to_vec(),
                                value: GffValue::LocString(LocString {
                                    strref: u32::MAX,
                                    strings: vec![(0, b"Intro.".to_vec())],
                                }),
                            },
                            GffField {
                                label: b"RepliesList".to_vec(),
                                value: GffValue::List(vec![GffStruct {
                                    id: 0,
                                    fields: vec![GffField {
                                        label: b"Index".to_vec(),
                                        value: GffValue::Dword(0),
                                    }],
                                }]),
                            },
                        ],
                    },
                    GffStruct {
                        id: 1,
                        fields: vec![
                            GffField {
                                label: b"Text".to_vec(),
                                value: GffValue::LocString(LocString {
                                    strref: u32::MAX,
                                    strings: vec![(0, b"Waiting on reply.".to_vec())],
                                }),
                            },
                            GffField {
                                label: b"RepliesList".to_vec(),
                                value: GffValue::List(vec![GffStruct {
                                    id: 0,
                                    fields: vec![GffField {
                                        label: b"Index".to_vec(),
                                        value: GffValue::Dword(1),
                                    }],
                                }]),
                            },
                        ],
                    },
                ]),
            },
            GffField {
                label: b"ReplyList".to_vec(),
                value: GffValue::List(vec![
                    GffStruct {
                        id: 0,
                        fields: vec![GffField {
                            label: b"EntriesList".to_vec(),
                            value: GffValue::List(vec![GffStruct {
                                id: 0,
                                fields: vec![GffField {
                                    label: b"Index".to_vec(),
                                    value: GffValue::Dword(1),
                                }],
                            }]),
                        }],
                    },
                    GffStruct {
                        id: 1,
                        fields: vec![GffField {
                            label: b"Text".to_vec(),
                            value: GffValue::LocString(LocString {
                                strref: u32::MAX,
                                strings: vec![(0, b"Done.".to_vec())],
                            }),
                        }],
                    },
                ]),
            },
        ],
    });

    let first_plain_dlg = Dlg::read(&GffStruct {
        id: 0,
        fields: vec![
            GffField {
                label: b"StartingList".to_vec(),
                value: GffValue::List(vec![GffStruct {
                    id: 0,
                    fields: vec![GffField {
                        label: b"Index".to_vec(),
                        value: GffValue::Dword(0),
                    }],
                }]),
            },
            GffField {
                label: b"EntryList".to_vec(),
                value: GffValue::List(vec![GffStruct {
                    id: 0,
                    fields: vec![
                        GffField {
                            label: b"Text".to_vec(),
                            value: GffValue::LocString(LocString {
                                strref: u32::MAX,
                                strings: vec![(0, b"Holding the world.".to_vec())],
                            }),
                        },
                        GffField {
                            label: b"RepliesList".to_vec(),
                            value: GffValue::List(vec![GffStruct {
                                id: 0,
                                fields: vec![GffField {
                                    label: b"Index".to_vec(),
                                    value: GffValue::Dword(0),
                                }],
                            }]),
                        },
                    ],
                }]),
            },
            GffField {
                label: b"ReplyList".to_vec(),
                value: GffValue::List(vec![GffStruct {
                    id: 0,
                    fields: vec![GffField {
                        label: b"Text".to_vec(),
                        value: GffValue::LocString(LocString {
                            strref: u32::MAX,
                            strings: vec![(0, b"Hold.".to_vec())],
                        }),
                    }],
                }]),
            },
        ],
    });

    let dialogues = BTreeMap::from([
        ("first_assign".into(), dlg_of(b"", b"probe_chain_assign")),
        ("first_delay".into(), dlg_of(b"", b"probe_chain_delay")),
        ("first_plain".into(), first_plain_dlg),
        ("second".into(), dlg_of(b"Second.", b"probe_second")),
        ("self_loop".into(), self_loop_dlg),
    ]);
    let second_bin = second_asm.build();
    let assign_bin = assign_asm.build();
    let delay_bin = delay_asm.build();
    let self_delay_bin = self_delay_asm.build();
    let unrelated_bin = unrelated_asm.build();
    let make_library = || {
        crate::probe::library(
            catalog,
            [
                ("probe_second", second_bin.clone()),
                ("probe_chain_assign", assign_bin.clone()),
                ("probe_chain_delay", delay_bin.clone()),
                ("probe_self_delay", self_delay_bin.clone()),
                ("probe_unrelated", unrelated_bin.clone()),
            ],
        )
        .with_dialogues(dialogues.clone(), BTreeMap::new())
    };

    let run =
        |first_dlg: &str, run_unrelated: bool| -> Result<(bool, bool, usize, usize), String> {
            let ground = crate::determinism::proving_ground();
            let mut data = (**ground.module().ok_or("no module")?).clone();
            data.entry.position = floor_at([-3.2, 0.0]);
            data.entry.yaw = crate::determinism::TURN_DEGREES;
            let npc1 = data.placements.len() as u32;
            data.placements.push(Placement::Own(ObjectData {
                kind: ObjectKind::Creature,
                tag: "npc1".into(),
                useable: true,
                ..ObjectData::unknown("npc1", floor_at([-2.0, 0.0]), 0.0)
            }));
            data.placements.push(Placement::Own(ObjectData {
                kind: ObjectKind::Creature,
                tag: "npc2".into(),
                useable: true,
                ..ObjectData::unknown("npc2", floor_at([-2.0, 1.0]), 0.0)
            }));
            let panel_index = data.placements.len() as u32;
            data.placements.push(Placement::Own(ObjectData {
                kind: ObjectKind::Placeable,
                tag: "unrelated_panel".into(),
                useable: true,
                scripts: vec![("OnUsed".into(), "probe_unrelated".into())],
                ..ObjectData::unknown("unrelated_panel", floor_at([-3.2, -1.0]), 0.0)
            }));
            let level = ground.with_module(data).with_scripts(make_library());
            let mut world = SimWorld::new(
                crate::WorldConfig {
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
            let snap0 = crate::step(
                &mut world,
                1,
                &TickInput::default(),
                8,
                StepReason::Authority,
            );
            let owner = snap0
                .entities
                .iter()
                .find(|e| e.kind == Kind::Object(ObjectKind::Creature, npc1))
                .map(|e| e.id.0)
                .ok_or("missing npc1")?;
            let player = snap0
                .body(Seat(0))
                .map(|e| e.id.0)
                .ok_or("missing player")?;
            let mut state = world.script_state().clone();
            state.talk.asked.push(Start {
                owner: ObjectId(owner),
                pc: ObjectId(player),
                asker: ObjectId(player),
                partner: ObjectId::INVALID,
                dialog: first_dlg.into(),
                bark: false,
                cue: None,
                after_talk: None,
            });
            world.set_script_state(state);

            let mut second_started = false;
            let mut unrelated_queued = false;
            let mut talked_count = 0usize;
            let mut ended_count = 0usize;
            let mut was_active = false;
            let mut replies_ready = false;
            let mut reply_byte = 0u8;
            let mut still = TickInput::default();
            still.insert(Seat(0), Command::default());
            for step in 2..=80u64 {
                let input = if run_unrelated && step == 3 {
                    let mut i = still.clone();
                    i.act(
                        Seat(0),
                        Action::Use {
                            object: panel_index,
                            verb: Verb::Use,
                        },
                    );
                    i
                } else if first_dlg == "self_loop" && replies_ready {
                    let mut i = TickInput::default();
                    reply_byte = answer(reply_byte, Pick::Reply(0));
                    let cmd = Command {
                        reply: reply_byte,
                        ..Command::default()
                    };
                    i.insert(Seat(0), cmd);
                    i
                } else {
                    still.clone()
                };
                let snap = crate::step(&mut world, step, &input, 100, StepReason::Authority);
                let active = !snap.talk.conversations.is_empty();
                replies_ready = snap
                    .talk
                    .conversations
                    .first()
                    .is_some_and(|c| !c.replies.is_empty());
                if active {
                    talked_count += 1;
                }
                if was_active && !active {
                    ended_count += 1;
                }
                was_active = active;
                for (_, n) in world.take_notices() {
                    if n == Notice::Said("second_started".into()) {
                        second_started = true;
                    }
                }
                if run_unrelated && step == 3 {
                    unrelated_queued |= world.script_state().actions.values().any(|q| {
                        q.iter().any(|queued| {
                            matches!(
                                queued.action,
                                crate::script::actions::Action::Converse { .. }
                            )
                        })
                    });
                }
            }
            Ok((second_started, unrelated_queued, talked_count, ended_count))
        };

    vec![
        (
            "silent_terminal_entry_chains_assigned_conversation",
            match run("first_assign", false) {
                Ok((started, ..)) => check(started, format!("second_started={started}")),
                Err(e) => Err(e),
            },
        ),
        (
            "terminal_entry_chains_delayed_conversation",
            match run("first_delay", false) {
                Ok((started, ..)) => check(started, format!("second_started={started}")),
                Err(e) => Err(e),
            },
        ),
        (
            "unrelated_start_while_held_still_refused",
            match run("first_plain", true) {
                Ok((started, queued, ..)) => check(
                    !started && !queued,
                    format!("started={started}, queued={queued}"),
                ),
                Err(e) => Err(e),
            },
        ),
        (
            "non_terminal_entry_does_not_requeue_self",
            match run("self_loop", false) {
                Ok((_, _, active_steps, ended)) => check(
                    ended == 1 && active_steps > 0 && active_steps < 35,
                    format!("ended={ended}, active_steps={active_steps}"),
                ),
                Err(e) => Err(e),
            },
        ),
    ]
}

/// Backwards saber slash (`BOTH_ATTACK_BACK`) ignores non-hostile bodies
/// behind the player and still triggers on hostiles behind the player.
pub fn back_attack_hostile_only_probes() -> Checks {
    use crate::combat::sheet::factions;
    use crate::input::buttons;
    use crate::motion::Anim;

    let attempt = |faction: u8| -> Result<(bool, String), String> {
        let ground = crate::determinism::proving_ground();
        let mut data = (**ground.module().ok_or("no module")?).clone();
        let entry = data.entry.position;
        let (sin, cos) = crate::math::sin_cos_deg(data.entry.yaw);
        let behind = [entry[0] - cos, entry[1] - sin, entry[2]];
        data.repute = crate::module::Repute {
            rows: vec![vec![100, 0, 100], vec![0, 100, 50], vec![100, 50, 100]],
        };
        data.placements.push(Placement::Own(ObjectData {
            sheet: Some(Sheet {
                faction,
                ..Sheet::dev_soldier()
            }),
            faction,
            ..ObjectData::bare(ObjectKind::Creature, "behind", behind)
        }));
        let mut world = SimWorld::new(
            crate::WorldConfig {
                sheet: Sheet::dev_jedi(),
                ..crate::WorldConfig::one_seat()
            },
            ground.with_module(data),
        )
        .map_err(|e| e.to_string())?;
        {
            let mut q = world
                .world
                .query::<(Option<&super::Avatar>, &mut Fighting)>();
            for (avatar, mut fighting) in q.iter_mut(&mut world.world) {
                if avatar.is_some() {
                    fighting.0.sheath = crate::combat::Sheath::Drawn;
                    fighting.0.saber.on = true;
                    fighting.0.saber.style = Some(crate::combat::saber::Style::Medium);
                }
            }
        }
        let mut triggered = false;
        let mut diag = String::new();
        for step in 1..=25u64 {
            let mut input = TickInput::default();
            input.insert(
                Seat(0),
                Command {
                    angles: crate::moves::view_angles(0.0, 0.0),
                    forward: -127,
                    buttons: buttons::ATTACK,
                    ..Command::default()
                },
            );
            let snap = crate::step(&mut world, step, &input, MSEC, StepReason::Authority);
            if let Some(me) = snap.body(Seat(0))
                && let (Some(ps), Some(f)) = (me.player, me.fighter.as_ref())
            {
                if step == 1 {
                    diag = format!(
                        "view1={:.1}, pos={:.2?}, behind={:.2?}, legs={:?}, torso={:?}, move={:?}, on={}, style={:?}",
                        ps.view[1],
                        ps.origin,
                        behind,
                        ps.legs.anim,
                        ps.torso.anim,
                        f.saber.current_move,
                        f.saber.on,
                        f.saber.style,
                    );
                }
                if matches!(
                    ps.legs.anim,
                    Anim::BOTH_ATTACK_BACK | Anim::BOTH_A2_STABBACK1
                ) || matches!(
                    ps.torso.anim,
                    Anim::BOTH_ATTACK_BACK | Anim::BOTH_A2_STABBACK1
                ) || matches!(
                    f.saber.current_move,
                    crate::combat::saber::Move::A_BACK
                        | crate::combat::saber::Move::A_BACKSTAB
                        | crate::combat::saber::Move::A_BACK_CR
                ) {
                    triggered = true;
                }
            }
        }
        Ok((triggered, diag))
    };

    let friendly = attempt(factions::FRIENDLY_1);
    let hostile = attempt(factions::HOSTILE_1);
    vec![(
        "back_attack_ignores_friendly_and_hits_hostile",
        match (friendly, hostile) {
            (Ok((friendly, fdiag)), Ok((hostile, hdiag))) => check(
                !friendly && hostile,
                format!("friendly={friendly} ({fdiag}), hostile={hostile} ({hdiag})"),
            ),
            (Err(e), _) | (_, Err(e)) => Err(e),
        },
    )]
}

/// During a blackout gap (`fade.alpha >= 0.99`, even when `fade.out == false`,
/// e.g. `wait_ms` of `SetGlobalFadeIn`), held attack buttons do not start
/// an attack; clearing the fade restores normal attacking.
pub fn blackout_holds_attack_probes() -> Checks {
    use crate::input::buttons;
    use crate::snapshot::Fade;

    let ground = crate::determinism::proving_ground();
    let mut world = match SimWorld::new(
        crate::WorldConfig {
            sheet: Sheet::dev_jedi(),
            ..crate::WorldConfig::one_seat()
        },
        ground,
    ) {
        Ok(world) => world,
        Err(e) => return vec![("blackout_stage", Err(e.to_string()))],
    };
    let baseline_snap = crate::step(
        &mut world,
        1,
        &TickInput::default(),
        MSEC,
        StepReason::Authority,
    );
    let baseline = baseline_snap
        .body(Seat(0))
        .and_then(|e| e.player)
        .map(|ps| ps.torso.anim);

    let level_fade = Fade::level_load(0);
    world.world.resource_mut::<super::Module>().fade = Some(Fade {
        wait_ms: 5000,
        length_ms: 1000,
        out: false,
        ..level_fade
    });

    let attack_cmd = Command {
        buttons: buttons::ATTACK,
        ..Command::default()
    };
    let swung = |snap: &Snapshot| {
        snap.body(Seat(0))
            .and_then(|e| e.player)
            .is_some_and(|ps| Some(ps.torso.anim) != baseline)
    };

    let mut attacked_in_blackout = false;
    for step in 2..=20u64 {
        let mut input = TickInput::default();
        input.insert(Seat(0), attack_cmd);
        let snap = crate::step(&mut world, step, &input, MSEC, StepReason::Authority);
        if swung(&snap) {
            attacked_in_blackout = true;
        }
    }

    world.world.resource_mut::<super::Module>().fade = Some(level_fade.cleared(0));
    let mut attacked_after_clear = false;
    for step in 21..=40u64 {
        let mut input = TickInput::default();
        input.insert(Seat(0), attack_cmd);
        let snap = crate::step(&mut world, step, &input, MSEC, StepReason::Authority);
        if swung(&snap) {
            attacked_after_clear = true;
        }
    }

    vec![(
        "blackout_gap_blocks_attack_until_clear",
        check(
            !attacked_in_blackout && attacked_after_clear,
            format!(
                "attacked_in_blackout={attacked_in_blackout}, attacked_after_clear={attacked_after_clear}"
            ),
        ),
    )]
}

/// The name of the dialog whose only reply says nothing.
const SILENT_REPLY: &str = "probe_silent_reply";

/// A world in which the player has just picked the first reply of `dialog`
/// in a conversation with a creature. Returns the world, the tick of the
/// pick and the snapshot after it. `SILENT_REPLY` is a dialog whose reply
/// says nothing.
fn after_pick(dialog: &str) -> Result<(SimWorld, u64, Snapshot), String> {
    let owner = ObjectData::creature("owner", "owner", by_entry(1.5, 0.0), Sheet::commoner());
    let lib = if dialog == SILENT_REPLY {
        let mut silent_dlg = talking(0, "");
        silent_dlg.replies[0].text.strref = u32::MAX;
        silent_dlg.replies[0].text.strings.clear();
        let mut extra = BTreeMap::new();
        extra.insert(SILENT_REPLY.to_string(), silent_dlg);
        crate::probe::library::<&str>(CATALOG, []).with_dialogues(extra, BTreeMap::new())
    } else {
        library()
    };
    let (mut world, first) = world_with(vec![owner], None, lib)?;
    let owner = id_of(&mut world, first)?;
    let mut tick = 1;
    let mut still = TickInput::default();
    still.insert(Seat(0), Command::default());
    let player = step(&mut world, tick, &still)
        .body(Seat(0))
        .map(|entity| entity.id.0)
        .ok_or("no player")?;
    let mut state = world.script_state().clone();
    state.talk.asked.push(Start {
        owner: ObjectId(owner),
        pc: ObjectId(player),
        asker: ObjectId(player),
        partner: ObjectId::INVALID,
        dialog: dialog.into(),
        bark: false,
        cue: None,
        after_talk: None,
    });
    world.set_script_state(state);
    tick += 1;
    let mut last = step(&mut world, tick, &still);
    for _ in 0..ANSWER_STEPS {
        if last
            .talk
            .conversations
            .first()
            .is_some_and(|c| c.until_ms == u64::MAX && !c.replies.is_empty())
        {
            break;
        }
        tick += 1;
        last = step(&mut world, tick, &still);
    }
    let mut pick_cmd = TickInput::default();
    pick_cmd.insert(
        Seat(0),
        Command {
            reply: answer(0, Pick::Reply(0)),
            ..Command::default()
        },
    );
    tick += 1;
    let after = step(&mut world, tick, &pick_cmd);
    Ok((world, tick, after))
}

/// A single-player reply pick records `Told::picked` (even when it immediately
/// ends the conversation) and round-trips through snapshot wire encoding, while a
/// silent reply leaves `picked` empty.
pub fn single_player_pick_records_reply_probes() -> Checks {
    let make =
        |dialog: &str| -> Result<(Option<crate::script::dialogue::PickedReply>, bool), String> {
            let (_, _, after) = after_pick(dialog)?;
            let picked = after.talk.picked.clone();
            let mut out = crate::wire::Writer::default();
            after.talk.encode(&mut out);
            let decoded = crate::script::dialogue::Told::decode(&mut crate::wire::Reader::new(
                "told", &out.0,
            ))
            .ok();
            let round_trip = decoded.as_ref().is_some_and(|t| t.picked == picked);
            Ok((picked, round_trip))
        };

    let res = (make("probe_talk"), make(SILENT_REPLY));
    vec![match res {
        (Ok((Some(picked), true)), Ok((None, true))) => (
            "single_player_pick_records_reply",
            check(
                picked.seq == 1 && picked.dialog == "probe_talk",
                format!("picked={picked:?}"),
            ),
        ),
        other => (
            "single_player_pick_records_reply",
            Err(format!("{other:?}")),
        ),
    }]
}

/// A recording that starts after the player picked a reply replays to its
/// own hashes. The recording is started from the world after the pick, 50
/// more ticks are recorded with a hash after each, and the recording is
/// written to bytes and read back before it is replayed. The script state's
/// bytes do not carry the reply last picked (`Talk::picked`), and the
/// snapshot does (`Told::picked`), so the replayed world must take the
/// reply from its start snapshot. One case picks a reply that is said, and
/// one picks a reply that says nothing, which records no pick.
pub fn picked_reply_survives_recording_probes() -> Checks {
    const TICKS: u64 = 50;
    let replayed = |dialog: &str, picks: bool| -> Result<String, String> {
        let (mut world, tick, start) = after_pick(dialog)?;
        if start.talk.picked.is_some() != picks {
            return Err(format!("the start shows the pick {:?}", start.talk.picked));
        }
        let level = world.level().clone();
        let mut recorder = crate::Recorder::new(1000 / MSEC, start, &level, 1, world.stance_ids())
            .with_script(world.script_state().clone());
        let mut still = TickInput::default();
        still.insert(Seat(0), Command::default());
        let mut last = None;
        for tick in tick + 1..=tick + TICKS {
            let after = step(&mut world, tick, &still);
            recorder.record(MSEC, &still, &after);
            last = Some(after);
        }
        let recording = recorder.finish(&last.ok_or("no tick recorded")?);
        let read = crate::Recording::decode(&recording.encode()).map_err(|e| e.to_string())?;
        match read.play(&level) {
            Ok(_) => Ok(format!("{TICKS} ticks replayed as recorded")),
            Err(divergence) => Err(format!(
                "the replay diverged by tick {} ({:?})",
                divergence.tick, divergence.reason
            )),
        }
    };
    [
        ("recording_after_a_picked_reply_replays", "probe_talk", true),
        (
            "recording_after_a_silent_reply_replays",
            SILENT_REPLY,
            false,
        ),
    ]
    .into_iter()
    .map(|(name, dialog, picks)| (name, replayed(dialog, picks)))
    .collect()
}

/// T3 probe: a non-staged DLG entry with zero replies speaks as a bark without
/// entering conversation mode, and still executes its entry and end scripts.
pub fn zero_reply_dlg_barks_without_entering_conversation_probes() -> Checks {
    let run = || -> Result<(usize, usize, Vec<String>), String> {
        let mut dlg = talking(0, "");
        dlg.entries[0].links.clear();
        dlg.replies.clear();
        dlg.entries[0].script.script = "probe_tell_tag".into();
        let mut extra = BTreeMap::new();
        extra.insert("probe_zero_reply".to_string(), dlg);
        let lib = crate::probe::library(CATALOG, [("probe_tell_tag", tells_tag())])
            .with_dialogues(extra, BTreeMap::new());
        let mut owner =
            ObjectData::creature("citizen", "citizen", by_entry(1.5, 0.0), Sheet::commoner());
        owner.scripts = vec![("ScriptEndDialogu".into(), "probe_tell_tag".into())];
        let (mut world, first) = world_with(vec![owner], None, lib)?;
        let owner_id = id_of(&mut world, first)?;
        let mut tick = 1u64;
        let still = TickInput::default();
        let player = step(&mut world, tick, &still)
            .body(Seat(0))
            .map(|e| e.id.0)
            .ok_or("no player")?;
        let mut st = world.script_state().clone();
        st.talk.asked.push(Start {
            owner: ObjectId(owner_id),
            pc: ObjectId(player),
            asker: ObjectId(player),
            partner: ObjectId::INVALID,
            dialog: "probe_zero_reply".into(),
            bark: false,
            cue: None,
            after_talk: None,
        });
        world.set_script_state(st);
        tick += 1;
        let snap = step(&mut world, tick, &still);
        let mut said = Vec::new();
        told(&mut world, &mut said);
        Ok((snap.talk.conversations.len(), snap.talk.barks.len(), said))
    };
    vec![match run() {
        Ok((convs, barks, said)) => (
            "zero_reply_dlg_barks_without_entering_conversation",
            check(
                convs == 0
                    && barks == 1
                    && said == vec!["citizen".to_string(), "citizen".to_string()],
                format!("convs={convs}, barks={barks}, said={said:?}"),
            ),
        ),
        Err(why) => (
            "zero_reply_dlg_barks_without_entering_conversation",
            Err(why),
        ),
    }]
}

/// Static doors (`Opens::Never`) that name another module, as both games'
/// programs treat them. While a static door is closed, the player cannot
/// target it, the transition banner does not name it, and using it does
/// nothing. Echoes of the Republic has 11 such doors that the mod means to
/// stay sealed (`sley99ad_dor9`, `sley99ai_dor0` and `sw_door_tat009` among
/// them). A script can still open a static door. Once it is open, it is
/// still no target, but the banner names it and walking into its doorway
/// leads out. K1's Yavin Space Station (`liv_m99aa`) works this way. Its
/// access panel opens the static door `yavinarea` by script, and the party
/// walks through it to the Ebon Hawk.
pub fn static_door_leads_out_only_when_open_probes() -> Checks {
    vec![
        ("static_door_shut_to_the_player", static_door_shut()),
        ("static_door_opened_by_script", static_door_opened()),
    ]
}

/// The player's body moved to `at` (metres across the floor).
fn put_player(world: &mut SimWorld, at: [f32; 3]) {
    let mut players = world.world.query::<(&super::Avatar, &mut super::Player)>();
    for (_, mut player) in players.iter_mut(&mut world.world) {
        player.0.origin[0] = at[0] / collision::UNIT;
        player.0.origin[1] = at[1] / collision::UNIT;
    }
}

/// Whether a transition is asked in the ten steps from `tick`. The first
/// step takes `input`, and the others take none.
fn leaves_within_ten(world: &mut SimWorld, tick: u64, input: &TickInput) -> bool {
    let idle = TickInput::default();
    (tick..tick + 10).any(|at| {
        let input = if at == tick { input } else { &idle };
        step(world, at, input).transition.is_some()
    })
}

/// Three closed doors that name another module, 2 m apart: a static door,
/// a normal door and a locked door. Only the normal door and the locked
/// door are targets. From 1 m in front of each door, the transition banner
/// names the normal door and the locked door. A use leads out through the
/// normal door only.
fn static_door_shut() -> Result<String, String> {
    const DOORS: [(&str, Opens); 3] = [
        ("static_exit", Opens::Never),
        ("normal_exit", Opens::Yes),
        ("locked_exit", Opens::Locked),
    ];
    let x_of = |nth: usize| 2.0 + 2.0 * nth as f32;
    let door = |nth: usize| {
        let (tag, opens) = DOORS[nth];
        let mut d = ObjectData::unknown(tag, by_entry(x_of(nth), 0.0), 0.0);
        d.kind = ObjectKind::Door;
        d.opens = opens;
        d.link = Some(crate::module::Link {
            module: "other_mod".into(),
            tag: "wp_in".into(),
            destination: None,
        });
        d
    };
    let fresh = || world_with((0..DOORS.len()).map(door).collect(), None, library());
    let (mut world, first) = fresh()?;
    let snapshot = step(&mut world, 1, &TickInput::default());
    let targeted: Vec<u32> = crate::target::candidates(world.level(), &snapshot, None)
        .into_iter()
        .filter(|c| c.kind == ObjectKind::Door && c.index >= first)
        .map(|c| c.index - first)
        .collect();
    // From 1 m in front of door `nth`: whether the banner names it, and
    // whether a use leads out through it.
    let named_and_used = |nth: usize| -> Result<(bool, bool), String> {
        let (mut world, first) = fresh()?;
        let near = by_entry(x_of(nth) - 1.0, 0.0);
        put_player(&mut world, near);
        let index = first + nth as u32;
        let snapshot = step(&mut world, 1, &TickInput::default());
        let looker = crate::target::Looker {
            feet: near,
            facing: [1.0, 0.0],
        };
        let named = crate::transition::faced(world.level(), None, &snapshot, &looker)
            .is_some_and(|faced| faced.index == index);
        let mut input = TickInput::default();
        let verb = Verb::Open;
        input.act(
            Seat(0),
            Action::Use {
                object: index,
                verb,
            },
        );
        Ok((named, leaves_within_ten(&mut world, 2, &input)))
    };
    let both: Vec<(bool, bool)> = (0..DOORS.len())
        .map(named_and_used)
        .collect::<Result<_, _>>()?;
    let (named, used): (Vec<bool>, Vec<bool>) = both.into_iter().unzip();
    check(
        targeted == [1, 2] && named == [false, true, true] && used == [false, true, false],
        format!(
            "of the static, normal and locked doors: targeted {targeted:?} (expected [1, 2]), \
             named by the banner {named:?} (expected [false, true, true]), \
             left through by a use {used:?} (expected [false, true, false])"
        ),
    )
}

/// The proving ground's own door, made a static door that names another
/// module. Its heartbeat opens it by script (`probe_open_self`), as Yavin
/// Space Station's access panel opens `yavinarea`. The player waits 4 m
/// before the doorway, and nothing leads out while the door opens. Once it
/// is open, the door is still no target. From 1.5 m before the doorway the
/// banner names it, and walking into the doorway leads out.
fn static_door_opened() -> Result<String, String> {
    const GATE: u32 = 0;
    const HEARTBEAT_STEPS: u64 = 2000;
    let ground = crate::determinism::proving_ground();
    let mut data = (**ground.module().ok_or("the ground has no module")?).clone();
    let Some(Placement::Own(gate)) = data.placements.first_mut() else {
        return Err("the ground's first object is not its door".into());
    };
    gate.opens = Opens::Never;
    gate.link = Some(crate::module::Link {
        module: "other_mod".into(),
        tag: "wp_in".into(),
        destination: None,
    });
    gate.scripts = vec![("OnHeartbeat".into(), "probe_open_self".into())];
    let level = ground.with_module(data).with_scripts(library());
    let mut world =
        SimWorld::new(crate::WorldConfig::one_seat(), level).map_err(|error| error.to_string())?;
    let point = crate::determinism::ground_point;
    put_player(&mut world, point(-4.0, 0.0, 0.0));
    let gate_state = |snapshot: &Snapshot| {
        (snapshot.entities.iter())
            .find(|entity| matches!(entity.kind, Kind::Object(ObjectKind::Door, GATE)))
            .and_then(|entity| entity.object)
            .map_or(0, |object| object.state)
    };
    let idle = TickInput::default();
    let (mut tick, mut left_early) = (0, false);
    let snapshot = loop {
        tick += 1;
        let snapshot = step(&mut world, tick, &idle);
        left_early |= snapshot.transition.is_some();
        if gate_state(&snapshot) != 0 || tick >= HEARTBEAT_STEPS {
            break snapshot;
        }
    };
    let opened = gate_state(&snapshot) != 0;
    let targeted = crate::target::candidates(world.level(), &snapshot, None)
        .iter()
        .any(|c| c.kind == ObjectKind::Door && c.index == GATE);
    let (middle, ahead) = (point(0.0, 0.0, 0.0), point(1.0, 0.0, 0.0));
    let looker = crate::target::Looker {
        feet: point(-1.5, 0.0, 0.0),
        facing: [ahead[0] - middle[0], ahead[1] - middle[1]],
    };
    let named = crate::transition::faced(world.level(), None, &snapshot, &looker)
        .is_some_and(|faced| faced.index == GATE);
    put_player(&mut world, middle);
    let walked = leaves_within_ten(&mut world, tick + 1, &idle);
    check(
        opened && !left_early && !targeted && named && walked,
        format!(
            "opened by its heartbeat {opened} (step {tick}), led out while opening {left_early}, \
             targeted once open {targeted}, named by the banner {named}, \
             led out through its doorway {walked}"
        ),
    )
}

/// An unvoiced computer terminal entry (`ConversationType = 1`) with no
/// delay (`Delay = u32::MAX`) offers its replies right away when one of its
/// worded replies has no condition (Echoes of the Republic's
/// `tatbnthntrterm`, `corbnthntrterm`, `yavgwing`). An entry with only a
/// silent reply still stays up for its reading time. So does an entry whose
/// only worded reply has a condition that fails, leaving a silent reply.
pub fn computer_terminal_unvoiced_replies_immediate_probes() -> Checks {
    // The first entry shown and the replies it offers, then the entry shown
    // after the first pick, and the entry shown once the second entry's
    // reading time has passed.
    type Shown = (u32, Vec<u32>, Option<u32>, Option<u32>);
    let run = || -> Result<Shown, String> {
        use fmt_odyssey::gff::{GffField, GffStruct, GffValue, LocString};
        let field = |label: &str, value| GffField {
            label: label.as_bytes().to_vec(),
            value,
        };
        let text = |s: &str| {
            GffValue::LocString(LocString {
                strref: u32::MAX,
                strings: vec![(0, s.as_bytes().to_vec())],
            })
        };
        let link = |index: u32| GffStruct {
            id: 0,
            fields: vec![field("Index", GffValue::Dword(index))],
        };
        // A link whose condition script is missing, which never holds.
        let failing = |index: u32| GffStruct {
            id: 0,
            fields: vec![
                field("Index", GffValue::Dword(index)),
                field("Active", GffValue::ResRef(b"no_such_cond".to_vec())),
            ],
        };
        let node = |fields: Vec<GffField>| GffStruct { id: 0, fields };
        let prompt = "[This is the Bounty Hunter Association terminal. Bounties are distributed \
                      through this terminal to hunters and freelancers. Return to this terminal \
                      after collecting the identification off of a target to receive payment. \
                      Would you like to download the latest bounties to your datapad?]";
        let dlg = fmt_odyssey::dlg::Dlg::read(&node(vec![
            field("ConversationType", GffValue::Int(1)),
            field(
                "EntryList",
                GffValue::List(vec![
                    node(vec![
                        field("Text", text(prompt)),
                        field("Delay", GffValue::Dword(u32::MAX)),
                        field("RepliesList", GffValue::List(vec![link(0), link(1)])),
                    ]),
                    node(vec![
                        field("Text", text("[Searching...]")),
                        field("Delay", GffValue::Dword(u32::MAX)),
                        field("RepliesList", GffValue::List(vec![link(2)])),
                    ]),
                    node(vec![
                        field("Text", text("[Access denied.]")),
                        field("Delay", GffValue::Dword(u32::MAX)),
                        field("RepliesList", GffValue::List(vec![failing(3), link(4)])),
                    ]),
                ]),
            ),
            field(
                "ReplyList",
                GffValue::List(vec![
                    node(vec![
                        field("Text", text("[Yes.]")),
                        field("EntriesList", GffValue::List(vec![link(1)])),
                    ]),
                    node(vec![field("Text", text("[No.]"))]),
                    node(vec![
                        field("Text", text("")),
                        field("EntriesList", GffValue::List(vec![link(2)])),
                    ]),
                    node(vec![field("Text", text("[Slice the lock.]"))]),
                    node(vec![field("Text", text(""))]),
                ]),
            ),
            field("StartingList", GffValue::List(vec![link(0)])),
        ]));
        let lib = crate::probe::library::<&str>(CATALOG, [])
            .with_dialogues([("bnty_dlg".into(), dlg)].into(), BTreeMap::new());
        let mut term = ObjectData::unknown("bnty_term", by_entry(1.5, 0.0), 0.0);
        term.kind = ObjectKind::Placeable;
        term.useable = true;
        term.conversation = "bnty_dlg".into();
        let (mut world, first) = world_with(vec![term], None, lib)?;
        let owner_id = id_of(&mut world, first)?;
        let mut still = TickInput::default();
        still.insert(Seat(0), Command::default());
        let mut tick = 1u64;
        let player = step(&mut world, tick, &still)
            .body(Seat(0))
            .map(|e| e.id.0)
            .ok_or("no player")?;
        let mut st = world.script_state().clone();
        st.talk.asked.push(Start {
            owner: ObjectId(owner_id),
            pc: ObjectId(player),
            asker: ObjectId(player),
            partner: ObjectId::INVALID,
            dialog: "bnty_dlg".into(),
            bark: false,
            cue: None,
            after_talk: None,
        });
        world.set_script_state(st);
        // Steps `ticks` times with `input` first, then still; the snapshot
        // of the last step.
        let mut wait = |ticks: u32, input: &TickInput| {
            let mut snap = None;
            for nth in 0..ticks {
                tick += 1;
                snap = Some(step(
                    &mut world,
                    tick,
                    if nth == 0 { input } else { &still },
                ));
            }
            snap.ok_or("no step".to_string())
        };
        let entry_of = |snap: &Snapshot| snap.talk.conversations.first().map(|c| c.entry);
        let snap = wait(9, &still)?;
        let conv = (snap.talk.conversations.first()).ok_or("computer conversation did not open")?;
        let (entry0, replies0) = (conv.entry, conv.replies.clone());
        let entry1 = entry_of(&wait(21, &picking(Pick::Reply(0)))?);
        // "[Searching...]" passes after its reading time, then "[Access
        // denied.]" shows. Its worded reply's condition fails, so it stays
        // up for its own reading time and does not end at once.
        let mut entry2 = None;
        for _ in 0..400 {
            entry2 = entry_of(&wait(1, &still)?);
            if entry2 != Some(1) {
                break;
            }
        }
        if entry2 == Some(2) {
            entry2 = entry_of(&wait(20, &still)?);
        }
        Ok((entry0, replies0, entry1, entry2))
    };
    vec![match run() {
        Ok((entry0, replies0, entry1, entry2)) => (
            "computer_terminal_unvoiced_replies_immediate",
            check(
                entry0 == 0 && replies0 == vec![0, 1] && entry1 == Some(1) && entry2 == Some(2),
                format!(
                    "entry0={entry0}, replies0={replies0:?}, entry1={entry1:?}, entry2={entry2:?}"
                ),
            ),
        ),
        Err(why) => ("computer_terminal_unvoiced_replies_immediate", Err(why)),
    }]
}
