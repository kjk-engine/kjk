//! `PARTYTABLE.res` into the story's party facts: the purse, the journal,
//! the galaxy map, the tutorials, the pazaak cards and the party's modes.
//! The party's characters come from `characters`.

use std::collections::BTreeMap;

use fmt_odyssey::save::PartyTable;
use saves::story::{Story, StoryGalaxy, StoryItem};
use sim::pazaak::Card;

use crate::install::Install;
use crate::items::clamp;
use crate::report::{Fact, Report};

/// kjk's tutorial bytes: one bit for each row of TSL's `tutorial.2da`.
const TUTORIAL_BYTES: usize = 33;

/// The swoop time that means none.
const NO_SWOOP_TIME: u32 = 0x7F00_0000;

/// The card of each entry of `PT_PAZAAKCARDS`, by its item's
/// `ModelVariation` (`docs/VANILLA-SAVES.md`, "Pazaak"): +1 to +6, −1 to
/// −6, ±1 to ±6, then TSL's Tie Breaker, Double, the two Flips and ±1 or
/// ±2.
pub const PAZAAK_CARDS: [u8; 23] = [
    7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 1, 2, 3, 4, 5, 6, 21, 20, 22, 23, 19,
];

/// Fills `story` with what the party table keeps beside its characters.
pub(crate) fn party_table(
    party: &PartyTable,
    install: &Install,
    story: &mut Story,
    report: &mut Report,
) {
    let money = |report: &mut Report, what: &str, value: i64| {
        clamp(report, || what.to_string(), value, 0, i64::from(i32::MAX)) as i32
    };
    story.gold = money(report, "The party's credits", party.gold);
    story.components = money(
        report,
        "The party's components",
        party.components.unwrap_or(0),
    );
    story.chemicals = money(
        report,
        "The party's chemicals",
        party.chemicals.unwrap_or(0),
    );
    story.party_ai = i32::try_from(party.ai_state).unwrap_or(0);
    story.solo = party.solo_mode;
    story.no_map = party.disable_map.unwrap_or(false);
    story.no_regen = party.disable_regen.unwrap_or(false);
    story.unselectable = party
        .available_npcs
        .iter()
        .enumerate()
        .filter(|(_, npc)| npc.available && !npc.selectable)
        .filter_map(|(number, _)| u8::try_from(number).ok())
        .collect();
    let mut tutorials: Vec<u8> = party
        .tutorials
        .iter()
        .copied()
        .take(TUTORIAL_BYTES)
        .collect();
    while tutorials.last() == Some(&0) {
        tutorials.pop();
    }
    story.tutorials = tutorials;
    if let Some(map) = &party.galaxy_map {
        let planets = |of: &dyn Fn(u32) -> bool| -> Vec<u8> {
            (0..16u8)
                .filter(|&planet| {
                    of(u32::from(planet))
                        && (install.tables.planets == 0
                            || usize::from(planet) < install.tables.planets)
                })
                .collect()
        };
        story.galaxy = StoryGalaxy {
            available: planets(&|planet| map.available(planet)),
            selectable: planets(&|planet| map.selectable(planet)),
            selected: u8::try_from(map.selected).ok(),
        };
    }
    let mut journal: Vec<_> = party.journal.iter().collect();
    journal.sort_by_key(|entry| (entry.date, entry.time));
    story.journal = journal
        .into_iter()
        .map(|entry| {
            (
                entry.plot_id.to_ascii_lowercase(),
                i32::try_from(entry.state).unwrap_or(0),
            )
        })
        .collect();
    report.push(Fact::Journal {
        quests: story.journal.len(),
    });
    if party.pazaak_side_deck.iter().any(|&card| card >= 0) {
        report.push(Fact::SideDeck);
    }
    let raw = &party.raw.root;
    let swoop = ["PT_SWOOP1", "PT_SWOOP2", "PT_SWOOP3"]
        .iter()
        .filter_map(|label| raw.uint(label))
        .any(|time| time != 0 && time != NO_SWOOP_TIME);
    if swoop {
        report.push(Fact::Swoop);
    }
    let logs = ["PT_FB_MSG_LIST", "PT_DLG_MSG_LIST", "PT_COM_MSG_LIST"]
        .iter()
        .any(|label| !raw.list(label).is_empty());
    if logs {
        report.push(Fact::Logs);
    }
    let pending = raw.list("PT_COST_MULT_LIS").last().is_some_and(|last| {
        ["DISPLAYSPENDING", "SOUNDPENDING"]
            .iter()
            .any(|label| last.int(label).unwrap_or(0) != 0)
    });
    if pending {
        report.push(Fact::PendingMessages);
    }
}

/// The pazaak card items the party holds: each saved count less row 0 of
/// `pazaakdecks.2da`, which kjk adds by itself, and never below 0.
pub(crate) fn pazaak_cards(party: &PartyTable, install: &Install) -> Vec<StoryItem> {
    let decks = &install.decks;
    let mut starting: BTreeMap<Card, i64> = BTreeMap::new();
    for card in decks.rows.first().into_iter().flatten() {
        *starting.entry(*card).or_insert(0) += 1;
    }
    let mut templates: BTreeMap<Card, &str> = BTreeMap::new();
    for (template, card) in &decks.cards {
        templates.entry(*card).or_insert(template);
    }
    party
        .pazaak_cards
        .iter()
        .zip(PAZAAK_CARDS)
        .filter_map(|(&count, variation)| {
            let card = Card::of(variation)?;
            let count = count - starting.get(&card).copied().unwrap_or(0);
            let template = templates.get(&card)?;
            (count > 0).then(|| StoryItem {
                template: template.to_string(),
                stack: count.min(i64::from(u16::MAX)) as u16,
                ..StoryItem::default()
            })
        })
        .collect()
}
