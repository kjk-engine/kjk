//! Saved items into the story's items. Each saved item is a full item with
//! no template name, so its template comes from the index
//! (`templates::ItemIndex`). An item without a template is reported and
//! left out. The import never invents an item.

use fmt_odyssey::save::{Equipped, Item};
use saves::story::StoryItem;
use sim::inventory::COLOUR_SLOT;

use crate::install::Install;
use crate::report::{Fact, Report};
use crate::templates::{Found, ItemIndex};

/// The items a translation brings over, and how many.
pub(crate) struct Items<'i, 'a> {
    pub index: &'i mut ItemIndex<'a>,
    pub install: &'a Install,
    pub count: usize,
}

/// The text of a saved name: its first typed string, else nothing.
pub(crate) fn text(name: Option<&fmt_odyssey::gff::LocString>) -> Option<String> {
    let (_, bytes) = name?.strings.first()?;
    let text = fmt_odyssey::code_page(bytes);
    (!text.trim().is_empty()).then_some(text)
}

impl Items<'_, '_> {
    /// The story items of `equipped` and `carried`, one holder's.
    pub fn held(
        &mut self,
        equipped: &[Equipped],
        carried: &[Item],
        report: &mut Report,
    ) -> Vec<StoryItem> {
        let mut out = Vec::new();
        // An item worn in a slot kjk does not know is carried instead.
        for worn in equipped {
            out.extend(self.item(&worn.item, slot_of(worn.slot), report));
        }
        for item in carried {
            out.extend(self.item(item, None, report));
        }
        out
    }

    /// The story item of `item`, worn in `slot` or carried; none when no
    /// template fits it.
    pub fn item(
        &mut self,
        item: &Item,
        slot: Option<u8>,
        report: &mut Report,
    ) -> Option<StoryItem> {
        let saved_name = self.install.text(item.name.as_ref());
        let Some(resolved) = self.index.resolve(item) else {
            report.unknown_item(
                saved_name.unwrap_or_else(|| item.tag.clone()),
                &item.tag,
                item.plot,
            );
            return None;
        };
        let name = saved_name.or_else(|| self.install.item_name(&resolved.template));
        report.names.name_item(&item.tag, name);
        if let Found::Tie(others) = &resolved.found {
            report.tie(&item.tag, &resolved.template, others);
        }
        let facts = &resolved.facts;
        let mut template = resolved.template.clone();
        let mut fitted = Vec::new();
        // A TSL item of an upgrade level whose kjk template takes no
        // upgrades loses what was fitted in it.
        let fitted_rows = item
            .upgrade_slots
            .map_or(0, |slots| slots.iter().filter(|&&row| row >= 0).count());
        if self.install.is_tsl()
            && facts.slot_kinds.is_empty()
            && item.raw.int("UpgradeLevel").unwrap_or(0) > 0
            && fitted_rows > 0
        {
            report.push(Fact::LostUpgrades {
                tag: item.tag.clone(),
                count: fitted_rows,
            });
        }
        if self.install.is_tsl() && !facts.slot_kinds.is_empty() {
            fitted = match item.upgrade_slots {
                Some(slots) => facts
                    .slot_kinds
                    .iter()
                    .zip(slots)
                    .map(|(&kind, row)| {
                        if kind == COLOUR_SLOT {
                            String::new()
                        } else {
                            self.upgrade(row).unwrap_or(String::new())
                        }
                    })
                    .collect(),
                None => facts.parts.clone(),
            };
            // A lightsaber's colour crystal picks its template: kjk keeps
            // the colour as the lightsaber's own template.
            let colour = facts
                .slot_kinds
                .iter()
                .position(|&kind| kind == COLOUR_SLOT)
                .and_then(|at| item.upgrade_slots?.get(at).copied());
            if let Some(recolour) = colour
                .and_then(|row| self.upgrade(row))
                .and_then(|crystal| self.index.facts(&crystal))
                .and_then(|crystal| {
                    self.install
                        .items
                        .recolour(&crystal, facts.base_item)
                        .map(str::to_string)
                })
            {
                template = recolour;
            }
        }
        let item_name = report.names.item(&item.tag);
        let stack = clamp(
            report,
            || format!("The stack size of the item \"{item_name}\""),
            item.stack_size,
            1,
            i64::from(u16::MAX),
        );
        let charges = clamp(
            report,
            || format!("The charges of the item \"{item_name}\""),
            item.charges,
            0,
            i64::from(u8::MAX),
        );
        self.count += 1;
        Some(StoryItem {
            template,
            slot,
            stack: stack as u16,
            charges: charges as u8,
            upgrades: item.upgrades,
            fitted,
            plot: Some(item.plot),
            droppable: Some(item.droppable),
            identified: Some(item.identified),
            non_equippable: Some(item.non_equippable),
            // Only a store's stock has `Infinite`. Every other item runs out.
            infinite: Some(item.raw.int("Infinite").is_some_and(|flag| flag != 0)),
        })
    }

    /// The template of `upgrade.2da` row `row`; none for -1 or a row the
    /// install lacks.
    fn upgrade(&self, row: i64) -> Option<String> {
        let name = self.install.upgrades.get(usize::try_from(row).ok()?)?;
        (!name.is_empty()).then(|| name.clone())
    }
}

/// The equipment slot whose bit is struct id `id`.
pub(crate) fn slot_of(id: u32) -> Option<u8> {
    (id.is_power_of_two() && id.trailing_zeros() < 20).then(|| id.trailing_zeros() as u8)
}

/// `value` held to `low..=high`; a value outside is reported as `what`.
pub(crate) fn clamp(
    report: &mut Report,
    what: impl FnOnce() -> String,
    value: i64,
    low: i64,
    high: i64,
) -> i64 {
    let to = value.clamp(low, high);
    if to != value {
        report.push(Fact::Clamped {
            what: what(),
            value,
            to,
        });
    }
    to
}
