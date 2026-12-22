//! The game's own names for the rows and templates a benchmark holds: a
//! table row's `name` strref read from `dialog.tlk` (classes, skills,
//! feats, powers), an item template's `LocalizedName`, and the label an
//! upgrade row has. A row or template the install does not name is shown
//! by its number or resref alone, never by a made-up name.

use fmt_odyssey::twoda::TwoDa;
use kjk_game::lifecycle::{Installer, ItemSearch};

/// What one game's install names.
pub(super) struct Names<'a> {
    installer: &'a Installer,
    search: ItemSearch<'a>,
    classes: Option<TwoDa>,
    skills: Option<TwoDa>,
    feats: Option<TwoDa>,
    powers: Option<TwoDa>,
    upgrades: Option<TwoDa>,
}

impl<'a> Names<'a> {
    pub fn new(installer: &'a Installer) -> Names<'a> {
        let table = |name: &str| installer.base_resolver().ok().and_then(|base| base.two_da(name));
        Names {
            installer,
            search: ItemSearch::new(installer),
            classes: table("classes"),
            skills: table("skills"),
            feats: table("feat"),
            powers: table("spells"),
            upgrades: table("upgrade"),
        }
    }

    /// The text of the strref in `table`'s `column` at `row`, if any.
    fn cell(&self, table: Option<&TwoDa>, row: usize, column: &str) -> Option<String> {
        let strref = table?.int(row, column).and_then(|value| u32::try_from(value).ok())?;
        let text = self.installer.text(strref)?;
        let text = text.trim();
        (!text.is_empty()).then(|| text.to_string())
    }

    fn row_name(&self, table: Option<&TwoDa>, row: u16) -> String {
        self.cell(table, usize::from(row), "name")
            .or_else(|| table?.text(usize::from(row), "label"))
            .unwrap_or_else(|| "(no name)".into())
    }

    pub fn class(&self, row: u8) -> String {
        self.row_name(self.classes.as_ref(), u16::from(row))
    }

    pub fn skill(&self, row: usize) -> String {
        self.row_name(self.skills.as_ref(), row as u16)
    }

    pub fn feat(&self, row: u16) -> String {
        self.row_name(self.feats.as_ref(), row)
    }

    pub fn power(&self, row: u16) -> String {
        self.row_name(self.powers.as_ref(), sim::combat::force::data_row(row))
    }

    /// The listed cost of power `row` in `spells.2da` (`forcepoints`), if
    /// the table gives one.
    pub fn power_cost(&self, row: u16) -> Option<i64> {
        self.powers
            .as_ref()?
            .int(usize::from(sim::combat::force::data_row(row)), "forcepoints")
    }

    /// An item template's name in the game's words.
    pub fn item(&self, template: &str) -> String {
        self.search
            .facts(template)
            .filter(|facts| facts.name != u32::MAX)
            .and_then(|facts| self.installer.text(facts.name))
            .map(|text| text.trim().to_string())
            .filter(|text| !text.is_empty())
            .unwrap_or_else(|| "(no name)".into())
    }

    /// The `upgrade.2da` rows a K1 item's upgrade bits name, by label.
    pub fn upgrades(&self, bits: u32) -> Vec<String> {
        (0..32)
            .filter(|bit| bits & (1 << bit) != 0)
            .map(|bit| {
                let label = self
                    .upgrades
                    .as_ref()
                    .and_then(|table| table.text(bit, "label"));
                label.map_or_else(|| format!("row {bit}"), |label| format!("row {bit} ({label})"))
            })
            .collect()
    }
}

/// The name of inventory slot `slot` (`INVENTORY_SLOT_*`).
pub(super) fn slot(slot: Option<u8>) -> &'static str {
    use sim::inventory::slots;
    match slot {
        None => "carried",
        Some(slots::HEAD) => "head",
        Some(slots::BODY) => "body",
        Some(slots::HANDS) => "hands",
        Some(slots::RIGHT_WEAPON) => "right hand",
        Some(slots::LEFT_WEAPON) => "left hand",
        Some(slots::LEFT_ARM) => "left arm",
        Some(slots::RIGHT_ARM) => "right arm",
        Some(slots::IMPLANT) => "implant",
        Some(slots::BELT) => "belt",
        Some(slots::RIGHT_WEAPON_2) => "second set, right hand",
        Some(slots::LEFT_WEAPON_2) => "second set, left hand",
        Some(_) => "other slot",
    }
}

/// The ability names, in the sheet's order.
pub(super) const ABILITIES: [&str; 6] = [
    "Strength",
    "Dexterity",
    "Constitution",
    "Intelligence",
    "Wisdom",
    "Charisma",
];
