//! The probes of TSL's Handmaiden at the door of the Telos academy (`kjk
//! sim probes --only "academy surrender"`), on the proving ground, no
//! install: a conversation shaped as `handmaiden` is where she demands
//! that the party lay down its weapons (`QUIRKS.md`, "The Handmaiden's
//! surrender reply leads to the imprisonment").
//!
//! The data's reply "All right - we mean no harm." runs the imprisonment
//! script with no step and links to no entry, so the conversation ends and
//! the party is never imprisoned. The rule applied to `handmaiden` copies
//! the script call and the link of "Very well. I did not come here to do
//! battle." onto that reply. The imprisonment's three steps then run in
//! order. The same shape under another name, as a mod's file would be, is
//! left as it is.

use super::talk_end_probes::{by_entry, id_of, picking, step, told, world_with};
use crate::combat::Sheet;
use crate::input::{Command, Seat, TickInput};
use crate::module::ObjectData;
use crate::probe::{Checks, check};
use crate::script::dialogue::fixes::handmaiden::{
    ENTRY_IMPRISON, IMPRISON, NO_HARM_STRREF, REPLY_NO_HARM, REPLY_VERY_WELL, VERY_WELL_STRREF,
};
use crate::script::dialogue::{Pick, Start};
use crate::script::dialogue_probes::talking;
use fmt_odyssey::dlg::{Call, Dlg, Link};
use fmt_odyssey::ncs::{Const, Op};
use script_ncs::probes::Asm;
use script_ncs::vm::ObjectId;
use std::collections::BTreeMap;

/// "Lay down your weapons and you shall not be harmed."
const ENTRY_DEMAND: usize = 310;
/// The silent reply after the imprisonment's entry, which runs its last
/// step.
const REPLY_LAST_STEP: usize = 471;

/// The routines the imprisonment's stand-in calls, as `nwscript.nss`
/// declares them.
const CATALOG: &str = r#"
// 0
void SendMessageToPC(object oPlayer, string szMessage);
// 1
object GetFirstPC();
// 2
string IntToString(int nInteger);
// 3
int GetScriptParameter(int nIndex);
"#;

/// The imprisonment's stand-in: it tells the player its step,
/// `SendMessageToPC(GetFirstPC(), IntToString(GetScriptParameter(1)))`.
fn tells_step() -> fmt_odyssey::ncs::Ncs {
    let mut asm = Asm::default();
    asm.op(Op::Const(Const::Int(1)))
        .op(Op::Action {
            routine: 3,
            args: 1,
        })
        .op(Op::Action {
            routine: 2,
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
    asm.build()
}

/// The imprisonment's call at `step`.
fn imprison(step: i32) -> Call {
    Call {
        script: IMPRISON.into(),
        ints: [step, 0, 0, 0, 0],
        ..Call::default()
    }
}

/// The demand's nodes as the data has them, at the places the rule reads.
/// The demand offers the surrender reply alone.
fn demand() -> Dlg {
    let mut dlg = talking(1, "");
    let (entry, reply, start) = (
        dlg.entries[0].clone(),
        dlg.replies[0].clone(),
        dlg.starts[0].clone(),
    );
    let link = |index: usize| Link {
        index: index as u32,
        ..start.clone()
    };
    dlg.entries = vec![entry; ENTRY_IMPRISON + 1];
    dlg.replies = vec![reply; REPLY_LAST_STEP + 1];
    for node in dlg.entries.iter_mut().chain(&mut dlg.replies) {
        node.links.clear();
    }
    dlg.starts = vec![link(ENTRY_DEMAND)];
    dlg.entries[ENTRY_DEMAND].links = vec![link(REPLY_NO_HARM)];
    let no_harm = &mut dlg.replies[REPLY_NO_HARM];
    no_harm.text.strref = NO_HARM_STRREF;
    no_harm.script = imprison(0);
    let very_well = &mut dlg.replies[REPLY_VERY_WELL];
    very_well.text.strref = VERY_WELL_STRREF;
    very_well.script = imprison(1);
    very_well.links = vec![link(ENTRY_IMPRISON)];
    let jump = &mut dlg.entries[ENTRY_IMPRISON];
    jump.script = imprison(2);
    jump.links = vec![link(REPLY_LAST_STEP)];
    let last = &mut dlg.replies[REPLY_LAST_STEP];
    last.text.strings.clear();
    last.script = imprison(3);
    dlg
}

/// The entries shown, in order, and the imprisonment's steps run, when the
/// main character takes the surrender reply of `dialog`. With `altered`,
/// that reply of `handmaiden` shows another talk-table line.
fn surrendered(dialog: &str, altered: bool) -> Result<(Vec<u32>, Vec<String>), String> {
    let mut other_line = demand();
    other_line.replies[REPLY_NO_HARM].text.strref += 1;
    let dialogues: BTreeMap<String, Dlg> = [
        ("handmaiden", if altered { other_line } else { demand() }),
        ("mod_handmaiden", demand()),
    ]
    .map(|(name, dlg)| (name.to_string(), dlg))
    .into();
    let library = crate::probe::library(CATALOG, [(IMPRISON, tells_step())])
        .with_dialogues(dialogues, BTreeMap::new());
    let owner = ObjectData::creature("owner", "owner", by_entry(1.5, 0.0), Sheet::commoner());
    let (mut world, first) = world_with(vec![owner], None, library)?;
    let owner = id_of(&mut world, first)?;
    let main_character = step(&mut world, 1, &TickInput::default())
        .body(Seat(0))
        .map(|entity| entity.id.0)
        .ok_or("no main character")?;
    let mut state = world.script_state().clone();
    state.talk.asked.push(Start {
        owner: ObjectId(owner),
        pc: ObjectId(main_character),
        asker: ObjectId(main_character),
        partner: ObjectId::INVALID,
        dialog: dialog.into(),
        bark: false,
        cue: None,
        after_talk: None,
    });
    world.set_script_state(state);
    let mut still = TickInput::default();
    still.insert(Seat(0), Command::default());
    let (mut entries, mut steps) = (Vec::new(), Vec::new());
    for tick in 2..4000 {
        let up = world
            .snapshot()
            .talk
            .conversations
            .first()
            .is_some_and(|c| c.entry as usize == ENTRY_DEMAND && c.offers());
        let input = if up {
            picking(Pick::Reply(0))
        } else {
            still.clone()
        };
        let snapshot = step(&mut world, tick, &input);
        told(&mut world, &mut steps);
        match snapshot.talk.conversations.first() {
            Some(talk) if entries.last() != Some(&talk.entry) => entries.push(talk.entry),
            None if !entries.is_empty() => return Ok((entries, steps)),
            _ => {}
        }
    }
    Err(format!("the conversation did not end; entries {entries:?}"))
}

pub fn probes() -> Checks {
    let (demand, imprison) = (ENTRY_DEMAND as u32, ENTRY_IMPRISON as u32);
    let expect = |dialog: &str, altered: bool, shown: &[u32], ran: &[&str]| {
        surrendered(dialog, altered).and_then(|(entries, steps)| {
            check(
                entries == shown && steps == ran,
                format!("entries shown {entries:?}, imprisonment steps {steps:?}"),
            )
        })
    };
    vec![
        (
            "surrender_ends_the_talk_in_other_file",
            expect("mod_handmaiden", false, &[demand], &["0"]),
        ),
        (
            "surrender_leads_to_imprisonment",
            expect("handmaiden", false, &[demand, imprison], &["1", "2", "3"]),
        ),
        (
            "surrender_other_talk_table_line_in_same_name_untouched",
            expect("handmaiden", true, &[demand], &["0"]),
        ),
    ]
}
