//! Corrections to mistakes in the games' own conversation data, applied
//! when a library takes its conversations in (`Library::with_dialogues`).
//! Each one names the conversation by its resref and checks the nodes it
//! changes, so a different file of the same name, from a mod, is left as
//! it is. `QUIRKS.md` has an entry for each.

use fmt_odyssey::dlg::{Dlg, Link, Node};

type Fix = fn(&mut Dlg);

/// By conversation resref, lowercase.
const FIXES: &[(&str, Fix)] = &[("dan14_cutscene", persuade_on_success_link)];

pub(crate) fn apply(name: &str, dlg: &mut Dlg) {
    for (_, fix) in FIXES.iter().filter(|(resref, _)| *resref == name) {
        fix(dlg);
    }
}

const ENTRY_SUCCESS: u32 = 83;
const ENTRY_FAILURE: u32 = 81;
const ENTRY_RAHASIA: u32 = 84;
const REPLY_PERSUADE: usize = 99;
const REPLY_SILENT: usize = 102;
const STRREFS: [(u32, u32); 3] = [
    (ENTRY_SUCCESS, 8870),
    (ENTRY_FAILURE, 8868),
    (ENTRY_RAHASIA, 8871),
];
const PERSUADE_STRREF: u32 = 8984;
const CHECK: &str = "k_con_perseasy";

fn plain(link: &Link, index: u32) -> bool {
    link.index == index && link.active.script.is_empty() && link.active2.script.is_empty()
}

/// K1's Sandral and Matale quarrel (`danm14ad`). Reply 99 links to the
/// "[Success]" entry with no condition. The silent reply 102 after it
/// links to Rahasia's entry only if the persuade roll `k_con_perseasy`
/// passes, so a second roll that fails ends the conversation. The roll
/// moves to the link out of reply 99, which falls back to the "[Failure]"
/// entry, as the other persuade replies of the file are built.
fn persuade_on_success_link(dlg: &mut Dlg) {
    let (Some(persuade), Some(silent)) = (
        dlg.replies.get(REPLY_PERSUADE),
        dlg.replies.get(REPLY_SILENT),
    ) else {
        return;
    };
    let texts_match = persuade.text.strref == PERSUADE_STRREF
        && silent.is_silent()
        && STRREFS.iter().all(|&(index, strref)| {
            dlg.entries
                .get(index as usize)
                .is_some_and(|entry: &Node| entry.text.strref == strref)
        });
    let [success, failure] = persuade.links.as_slice() else {
        return;
    };
    let [rahasia] = silent.links.as_slice() else {
        return;
    };
    let as_built = texts_match
        && plain(success, ENTRY_SUCCESS)
        && plain(failure, ENTRY_FAILURE)
        && rahasia.index == ENTRY_RAHASIA
        && !rahasia.not
        && rahasia.active.script == CHECK
        && rahasia.active2.script.is_empty();
    if !as_built {
        return;
    }
    let roll = std::mem::take(&mut dlg.replies[REPLY_SILENT].links[0].active);
    dlg.replies[REPLY_PERSUADE].links[0].active = roll;
}
