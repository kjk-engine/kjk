//! The probes of K1's Sandral and Matale quarrel (`kjk sim probes --only
//! "persuade roll"`), on the proving ground, no install: a conversation
//! shaped as `dan14_cutscene` is, with its persuade roll `k_con_perseasy`
//! set to fail or to pass (`QUIRKS.md` Q-0764).
//!
//! The data makes the roll on the link out of the silent reply that follows
//! the "[Success]" entry, so a failed roll ends the conversation there. The
//! rule applied to `dan14_cutscene` moves it to the link out of the persuade
//! reply, which falls back to the "[Failure]" entry. The same shape under
//! another name, as a mod's file would be, is left as it is.

use super::talk_end_probes::{CATALOG, by_entry, id_of, picking, step, world_with};
use crate::combat::Sheet;
use crate::input::{Command, Seat, TickInput};
use crate::module::ObjectData;
use crate::probe::{Checks, check};
use crate::script::dialogue::fixes::dan14::{
    ENTRY_FAILURE, ENTRY_RAHASIA, ENTRY_STRREFS, ENTRY_SUCCESS, PERSUADE_STRREF, REPLY_PERSUADE,
    REPLY_SILENT, ROLL,
};
use crate::script::dialogue::{Pick, Start};
use crate::script::dialogue_probes::talking;
use fmt_odyssey::dlg::{Dlg, Link};
use fmt_odyssey::ncs::{Const, Op, Ty};
use script_ncs::probes::Asm;
use script_ncs::vm::ObjectId;
use std::collections::BTreeMap;

const ENTRY_START: usize = 78;

fn returns(value: i32) -> fmt_odyssey::ncs::Ncs {
    let mut asm = Asm::default();
    asm.op(Op::Rsadd(Ty::Int))
        .to(Op::Jsr, "body")
        .op(Op::Retn)
        .label("body")
        .op(Op::Const(Const::Int(value)))
        .op(Op::CpDownSp {
            offset: -8,
            size: 4,
        })
        .op(Op::MovSp(-4))
        .op(Op::Retn);
    asm.build()
}

/// The quarrel's nodes as the data has them, at the places the rule reads.
fn quarrel() -> Dlg {
    let mut dlg = talking(1, "");
    let (entry, reply, start) = (
        dlg.entries[0].clone(),
        dlg.replies[0].clone(),
        dlg.starts[0].clone(),
    );
    let link = |index: usize, active: &str| Link {
        index: index as u32,
        active: fmt_odyssey::dlg::Call {
            script: active.into(),
            ..Default::default()
        },
        ..start.clone()
    };
    dlg.entries = vec![entry; ENTRY_RAHASIA + 1];
    dlg.replies = vec![reply; 103];
    for entry in &mut dlg.entries {
        entry.links.clear();
    }
    for reply in &mut dlg.replies {
        reply.links.clear();
    }
    for (index, strref) in ENTRY_STRREFS {
        dlg.entries[index].text.strref = strref;
    }
    dlg.starts = vec![link(ENTRY_START, "")];
    dlg.entries[ENTRY_START].links = vec![link(REPLY_PERSUADE, "")];
    dlg.replies[REPLY_PERSUADE].text.strref = PERSUADE_STRREF;
    dlg.replies[REPLY_PERSUADE].links = vec![link(ENTRY_SUCCESS, ""), link(ENTRY_FAILURE, "")];
    dlg.entries[ENTRY_SUCCESS].links = vec![link(REPLY_SILENT, "")];
    dlg.replies[REPLY_SILENT].text.strings.clear();
    dlg.replies[REPLY_SILENT].links = vec![link(ENTRY_RAHASIA, ROLL)];
    dlg
}

/// The entries shown, in order, when the main character takes the persuade
/// reply of `dialog` and the roll `k_con_perseasy` is `roll`.
fn shown(dialog: &str, roll: i32, altered: bool) -> Result<Vec<u32>, String> {
    let mut other_line = quarrel();
    other_line.replies[REPLY_PERSUADE].text.strref += 1;
    let dialogues: BTreeMap<String, Dlg> = [
        (
            "dan14_cutscene",
            if altered { other_line } else { quarrel() },
        ),
        ("mod_quarrel", quarrel()),
    ]
    .map(|(name, dlg)| (name.to_string(), dlg))
    .into();
    let library = crate::probe::library(CATALOG, [(ROLL, returns(roll))])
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
    let mut entries = Vec::new();
    let mut tick = 1;
    for _ in 0..4000 {
        tick += 1;
        let up = world
            .snapshot()
            .talk
            .conversations
            .first()
            .is_some_and(|c| c.entry as usize == ENTRY_START && c.offers());
        let input = if up {
            picking(Pick::Reply(0))
        } else {
            still.clone()
        };
        let snapshot = step(&mut world, tick, &input);
        match snapshot.talk.conversations.first() {
            Some(talk) if entries.last() != Some(&talk.entry) => entries.push(talk.entry),
            None if !entries.is_empty() => return Ok(entries),
            _ => {}
        }
    }
    Err(format!("the conversation did not end; entries {entries:?}"))
}

pub fn probes() -> Checks {
    let (start, success, failure, rahasia) = (
        ENTRY_START as u32,
        ENTRY_SUCCESS as u32,
        ENTRY_FAILURE as u32,
        ENTRY_RAHASIA as u32,
    );
    let expect = |dialog: &str, roll: i32, altered: bool, want: &[u32]| {
        shown(dialog, roll, altered)
            .and_then(|entries| check(entries == want, format!("entries shown {entries:?}")))
    };
    vec![
        (
            "persuade_roll_failed_ends_after_success_in_other_file",
            expect("mod_quarrel", 0, false, &[start, success]),
        ),
        (
            "persuade_roll_passed_in_other_file",
            expect("mod_quarrel", 1, false, &[start, success, rahasia]),
        ),
        (
            "persuade_roll_failed_shows_failure",
            expect("dan14_cutscene", 0, false, &[start, failure]),
        ),
        (
            "persuade_roll_passed_shows_success_then_rahasia",
            expect("dan14_cutscene", 1, false, &[start, success, rahasia]),
        ),
        (
            "persuade_roll_other_talk_table_line_in_same_name_untouched",
            expect("dan14_cutscene", 0, true, &[start, success]),
        ),
    ]
}
