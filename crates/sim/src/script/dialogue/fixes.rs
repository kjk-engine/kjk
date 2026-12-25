//! Corrections to mistakes in the games' own conversation data, applied
//! when a library takes its conversations in (`Library::with_dialogues`).
//! Each one names the conversation by its resref and checks the nodes it
//! changes, so a different file of the same name, from a mod, is left as
//! it is. `QUIRKS.md` has an entry for each.

use fmt_odyssey::dlg::{Dlg, Link};

type Fix = fn(&mut Dlg);

/// By conversation resref, lowercase.
const FIXES: &[(&str, Fix)] = &[
    ("dan14_cutscene", dan14::persuade_on_success_link),
    ("handmaiden", handmaiden::surrender_leads_to_imprisonment),
];

pub(crate) fn apply(name: &str, dlg: &mut Dlg) {
    for (_, fix) in FIXES.iter().filter(|(resref, _)| *resref == name) {
        fix(dlg);
    }
}

/// Whether `link` goes to node `index` with no condition.
fn unconditional_to(link: &Link, index: usize) -> bool {
    link.index as usize == index
        && link.active.script.is_empty()
        && link.active2.script.is_empty()
        && !link.not
        && !link.not2
}

/// K1's Sandral and Matale quarrel on Dantooine (`dan14_cutscene`): its
/// nodes and lines, and its fix.
pub(crate) mod dan14 {
    use super::unconditional_to;
    use fmt_odyssey::dlg::Dlg;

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

/// TSL's Handmaiden at the door of the Telos academy (`handmaiden`): the
/// nodes of her demand that the party lay down its weapons, and its fix.
pub(crate) mod handmaiden {
    use super::unconditional_to;
    use fmt_odyssey::dlg::Dlg;

    /// The entry that runs the imprisonment's second step: Atton and Kreia
    /// are put in cells, and the global `262TEL_Atton_Talk` is set to 1.
    pub(crate) const ENTRY_IMPRISON: usize = 314;
    /// "All right - we mean no harm.", which leads nowhere.
    pub(crate) const REPLY_NO_HARM: usize = 464;
    /// "Very well. I did not come here to do battle.", which leads to the
    /// imprisonment.
    pub(crate) const REPLY_VERY_WELL: usize = 467;
    pub(crate) const NO_HARM_STRREF: u32 = 132352;
    pub(crate) const VERY_WELL_STRREF: u32 = 49314;
    /// The script that runs the imprisonment, one step for each value of
    /// its first parameter.
    pub(crate) const IMPRISON: &str = "a_262imprison";

    /// The reply "All right - we mean no harm." runs `a_262imprison` with
    /// no step and links to no entry, so the conversation ends with the
    /// party free and `262TEL_Atton_Talk` never set. The fix copies the
    /// script call and the link of "Very well. I did not come here to do
    /// battle." onto it. Aspyr's corrected copy in the game's `override`
    /// folder and TSLRCM's copy make the same change. Those copies are left
    /// as they are.
    pub(super) fn surrender_leads_to_imprisonment(dlg: &mut Dlg) {
        let (Some(no_harm), Some(very_well), Some(imprison)) = (
            dlg.replies.get(REPLY_NO_HARM),
            dlg.replies.get(REPLY_VERY_WELL),
            dlg.entries.get(ENTRY_IMPRISON),
        ) else {
            return;
        };
        let runs_imprison = |script: &str| script.eq_ignore_ascii_case(IMPRISON);
        let as_built = no_harm.text.strref == NO_HARM_STRREF
            && no_harm.links.is_empty()
            && runs_imprison(&no_harm.script.script)
            && no_harm.script.ints == [0; 5]
            && very_well.text.strref == VERY_WELL_STRREF
            && runs_imprison(&very_well.script.script)
            && matches!(very_well.links.as_slice(), [link] if unconditional_to(link, ENTRY_IMPRISON))
            && runs_imprison(&imprison.script.script);
        if !as_built {
            return;
        }
        let (script, links) = (very_well.script.clone(), very_well.links.clone());
        let no_harm = &mut dlg.replies[REPLY_NO_HARM];
        no_harm.script = script;
        no_harm.links = links;
    }
}
