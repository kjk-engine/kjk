//! Corrections to mistakes in the games' own conversation data, applied
//! when a library takes its conversations in (`Library::with_dialogues`).
//! Each one names the conversation by its resref and checks the nodes it
//! changes, so a different file of the same name, from a mod, is left as
//! it is. `QUIRKS.md` has an entry for each.

use fmt_odyssey::dlg::Dlg;

type Fix = fn(&mut Dlg);

/// By conversation resref, lowercase.
const FIXES: &[(&str, Fix)] = &[("dan14_cutscene", dan14::persuade_on_success_link)];

pub(crate) fn apply(name: &str, dlg: &mut Dlg) {
    for (_, fix) in FIXES.iter().filter(|(resref, _)| *resref == name) {
        fix(dlg);
    }
}

/// K1's Sandral and Matale quarrel on Dantooine (`dan14_cutscene`): its
/// nodes and lines, and its fix.
pub(crate) mod dan14 {
    use fmt_odyssey::dlg::{Dlg, Link};

    pub(crate) const ENTRY_SUCCESS: usize = 83;
    pub(crate) const ENTRY_FAILURE: usize = 81;
    pub(crate) const ENTRY_RAHASIA: usize = 84;
    pub(crate) const REPLY_PERSUADE: usize = 99;
    pub(crate) const REPLY_SILENT: usize = 102;
    /// The talk-table lines of the three entries and of the persuade reply.
    pub(crate) const ENTRY_STRREFS: [(usize, u32); 3] = [
        (ENTRY_SUCCESS, 8870),
        (ENTRY_FAILURE, 8868),
        (ENTRY_RAHASIA, 8871),
    ];
    pub(crate) const PERSUADE_STRREF: u32 = 8984;
    pub(crate) const ROLL: &str = "k_con_perseasy";

    fn unconditional_to(link: &Link, entry: usize) -> bool {
        link.index as usize == entry
            && link.active.script.is_empty()
            && link.active2.script.is_empty()
            && !link.not
            && !link.not2
    }

    /// K1's Sandral and Matale quarrel (`danm14ad`). The roll moves from the
    /// silent reply's link to Rahasia's entry onto the persuade reply's link to
    /// the "[Success]" entry, which then falls back to the "[Failure]" entry.
    pub(super) fn persuade_on_success_link(dlg: &mut Dlg) {
        let (Some(persuade), Some(silent)) = (
            dlg.replies.get(REPLY_PERSUADE),
            dlg.replies.get(REPLY_SILENT),
        ) else {
            return;
        };
        let [success, failure] = persuade.links.as_slice() else {
            return;
        };
        let [rahasia] = silent.links.as_slice() else {
            return;
        };
        let lines_match = persuade.text.strref == PERSUADE_STRREF
            && ENTRY_STRREFS.iter().all(|&(index, strref)| {
                dlg.entries
                    .get(index)
                    .is_some_and(|entry| entry.text.strref == strref)
            });
        let as_built = lines_match
            && silent.is_silent()
            && unconditional_to(success, ENTRY_SUCCESS)
            && unconditional_to(failure, ENTRY_FAILURE)
            && rahasia.index as usize == ENTRY_RAHASIA
            && !rahasia.not
            && rahasia.active.script == ROLL
            && rahasia.active2.script.is_empty();
        if !as_built {
            return;
        }
        let roll = std::mem::take(&mut dlg.replies[REPLY_SILENT].links[0].active);
        dlg.replies[REPLY_PERSUADE].links[0].active = roll;
    }
}
