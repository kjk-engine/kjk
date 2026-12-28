//! Action bar rules, wheel listing, automatic fill, and wire encoding (stored
//! state lives in [`sim_world::combat::bar`]).

use std::collections::BTreeMap;

pub use sim_world::combat::bar::{
    Bar, BarRules, Content, Contents, FILLED, FeatLine, Group, KEPT, SLOTS,
};
use sim_world::combat::bar::{Bit, EMPTY, OTHER_BITS};

use crate::combat::force;
use crate::combat::items::Shelf;
use crate::combat::sheet::{Powers, Rows, Sheet, skills};
use crate::combat::spells;
use crate::script::Library;
use crate::wire::{DecodeError, Reader, Writer};

/// What the lists and the fill need to know beyond the sheet.
pub struct Rules<'a> {
    pub hostile: &'a dyn Fn(u16) -> bool,
    pub prerequisites: &'a BTreeMap<u16, [Option<u16>; 2]>,
    pub library: Option<&'a Library>,
    pub game: crate::combat::passive::Game,
    pub mines: bool,
    pub devices: &'a [u16],
}

impl BarRules for Rules<'_> {
    fn is_lower_tier(&self, sheet: &Sheet, row: u16) -> bool {
        lower_tier(sheet, self, row)
    }
}

impl Rules<'_> {
    pub fn with<R>(
        game: crate::combat::passive::Game,
        library: Option<&Library>,
        (mines, devices): (bool, &[u16]),
        run: impl FnOnce(&Rules) -> R,
    ) -> R {
        let hostile = |row: u16| match library {
            Some(library) => {
                library.spell(row).hostile
                    || matches!(
                        row,
                        spells::FORCE_POWER_DROID_TRICK | spells::FORCE_POWER_DROID_CONFUSION
                    )
            }
            None => force::Shapes::none()
                .of_row(row)
                .is_some_and(|(power, _)| !force::on_own_side(power)),
        };
        run(&Rules {
            game,
            hostile: &hostile,
            prerequisites: match library {
                Some(library) => &library.classes().prerequisites,
                None => chains(),
            },
            library,
            mines,
            devices,
        })
    }

    pub fn hostile(&self, row: u16) -> bool {
        (self.hostile)(force::data_row(row))
    }

    pub fn group(&self, content: Content) -> Group {
        match content {
            Content::Power(row) if self.hostile(row) => Group::Offensive,
            Content::Power(_) => Group::Defensive,
            Content::Item(_) | Content::Device(_) => Group::Items,
            Content::Mine | Content::Stealth | Content::Feat(_) => Group::Other,
        }
    }
}

fn chains() -> &'static BTreeMap<u16, [Option<u16>; 2]> {
    static CHAINS: std::sync::OnceLock<BTreeMap<u16, [Option<u16>; 2]>> =
        std::sync::OnceLock::new();
    CHAINS.get_or_init(|| {
        let shapes = force::Shapes::none();
        let rows = || (0..Powers::ROWS).filter_map(|row| Some((row, shapes.of_row(row)?)));
        rows()
            .filter(|(_, (_, level))| *level > 1)
            .map(|(row, (power, level))| {
                let mut below = rows()
                    .filter(move |(_, tier)| *tier == (power, level - 1))
                    .map(|(below, _)| below);
                (row, [below.next(), below.next()])
            })
            .collect()
    })
}

const SHELVES: [Shelf; 5] = [
    Shelf::Medpac,
    Shelf::Grenade,
    Shelf::Launcher,
    Shelf::Stim,
    Shelf::Shield,
];

fn carries(sheet: &Sheet, shelf: Shelf) -> bool {
    if shelf == Shelf::Launcher && !sheet.gear.has(super::gear::traits::WRIST_LAUNCHER) {
        return false;
    }
    sheet
        .items
        .iter()
        .flatten()
        .any(|carried| carried.count > 0 && carried.kind().shelf() == shelf)
}

fn powers(sheet: &Sheet, rules: &Rules) -> Vec<u16> {
    force::choices(&force::known_powers(sheet), rules.library)
}

/// A known power that is a prerequisite of another known power.
pub fn lower_tier(sheet: &Sheet, rules: &Rules, row: u16) -> bool {
    let known = force::known_powers(sheet);
    known.has(row)
        && rules
            .prerequisites
            .iter()
            .any(|(power, needs)| known.has(*power) && needs.contains(&Some(row)))
}

fn others<'a>(sheet: &'a Sheet, rules: &Rules) -> impl Iterator<Item = Content> + 'a {
    let items = SHELVES
        .into_iter()
        .filter(|shelf| carries(sheet, *shelf))
        .map(Content::Item);
    let mines = rules.mines && sheet.skills[skills::DEMOLITIONS] > 0;
    let stealth = crate::combat::passive::can_enter_stealth(sheet, rules.game);
    items
        .chain(mines.then_some(Content::Mine))
        .chain(stealth.then_some(Content::Stealth))
}

pub fn assignable(sheet: &Sheet, rules: &Rules) -> Vec<Content> {
    powers(sheet, rules)
        .into_iter()
        .map(Content::Power)
        .chain(FeatLine::known_by(sheet).map(Content::Feat))
        .chain(others(sheet, rules))
        .chain(rules.devices.iter().copied().map(Content::Device))
        .collect()
}

/// What the power wheel lists for a character with `sheet`, sorted by group
/// (`Rules::group`). It lists the Force powers the character can cast, the
/// kinds of items it carries, mines, stealth mode, the feat attacks that fit
/// the weapon in `hand`, and the devices the party carries
/// (`Rules::devices`). An entry that is on the action bar is left out, except
/// a kind of item the character still carries (`carried`).
///
/// A device is listed for as long as the party carries it, as the original
/// games list such an item in the personal action menu. The bar only offers
/// a device once, in a free slot (`Bar::place_devices`), so a device that
/// found the bar full, or that the player took off the bar, can still be
/// used from the wheel.
pub fn wheel(
    sheet: &Sheet,
    rules: &Rules,
    hand: u8,
    carried: &dyn Fn(Shelf) -> bool,
) -> Vec<Content> {
    let bar = &sheet.bar;
    let feats = FeatLine::known_by(sheet).filter(|line| line.fits(sheet, hand));
    let kept = |content: &Content| match content {
        Content::Item(shelf) if carried(*shelf) => true,
        _ => bar.slot_of(*content).is_none(),
    };
    let devices = rules.devices.iter().copied().map(Content::Device);
    let mut listed: Vec<Content> = powers(sheet, rules)
        .into_iter()
        .filter(|row| !bar.hidden(sheet, rules, *row))
        .map(Content::Power)
        .chain(others(sheet, rules))
        .chain(devices)
        .chain(feats.map(Content::Feat))
        .filter(kept)
        .collect();
    listed.sort_by_key(|content| rules.group(*content));
    listed
}

fn holds_devices(versions: crate::wire::Versions) -> bool {
    versions.snapshot >= crate::since::snapshot::FIX_SONIC_EMITTER_BAR.1
}

fn holds_launcher(versions: crate::wire::Versions) -> bool {
    versions.snapshot >= crate::since::snapshot::DISCORD_COMBAT_FORCE_RULES_2026_12_05.1
}

fn encode_contents_as(contents: &Contents, out: &mut Writer, versions: crate::wire::Versions) {
    write_rows(&contents.powers, out);
    let mut others = contents.others;
    if !holds_launcher(versions)
        && let Bit::Other(bit) = Content::Item(Shelf::Launcher).bit()
    {
        others.remove(bit);
    }
    write_rows(&others, out);
    if holds_devices(versions) {
        write_rows(&contents.devices, out);
    }
}

fn decode_contents(input: &mut Reader) -> Result<Contents, DecodeError> {
    let powers = read_rows(input, "action bar power seen")?;
    let at = input.at();
    let others: Rows<1> = read_rows(input, "action bar content seen")?;
    if others.rows().any(|bit| usize::from(bit) >= OTHER_BITS) {
        return Err(input.invalid("action bar content seen", at));
    }
    let devices = if input.since(crate::since::snapshot::FIX_SONIC_EMITTER_BAR) {
        read_rows(input, "action bar device seen")?
    } else {
        Powers::default()
    };
    Ok(Contents {
        powers,
        others,
        devices,
    })
}

pub(crate) trait BarSimExt: Sized {
    fn settle(&mut self, sheet: &Sheet, rules: &Rules, hand: u8) -> bool;
    fn encode(&self, out: &mut Writer);
    fn encode_as(&self, out: &mut Writer, versions: crate::wire::Versions);
    fn decode(input: &mut Reader) -> Result<Self, DecodeError>;
}

impl BarSimExt for Bar {
    fn settle(&mut self, sheet: &Sheet, rules: &Rules, hand: u8) -> bool {
        let before = *self;
        if !self.filled {
            first_fill(self, sheet, rules, hand);
        } else if learned(self, sheet) {
            place_learned(self, sheet, rules);
        }
        *self != before
    }

    fn encode(&self, out: &mut Writer) {
        self.encode_as(out, crate::wire::Versions::THIS_BUILD);
    }

    fn encode_as(&self, out: &mut Writer, versions: crate::wire::Versions) {
        let ten = versions.snapshot >= crate::since::snapshot::FEAT_ACTION_BAR_TEN_SLOTS.1;
        let stored = if ten { SLOTS } else { KEPT };
        let devices = holds_devices(versions);
        let launcher = holds_launcher(versions);
        for slot in &self.slots[..stored] {
            let slot = slot.filter(|content| {
                (devices || !matches!(content, Content::Device(_)))
                    && (launcher || !matches!(content, Content::Item(Shelf::Launcher)))
            });
            match slot.map(Content::code) {
                None => out.u8(EMPTY),
                Some((tag, value)) => {
                    out.u8(tag);
                    out.u16(value);
                }
            }
        }
        write_rows(&self.hidden, out);
        write_rows(&self.unhidden, out);
        encode_contents_as(&self.seen, out, versions);
        out.u8(u8::from(self.filled));
    }

    fn decode(input: &mut Reader) -> Result<Bar, DecodeError> {
        let mut bar = Bar::default();
        let stored = if input.since(crate::since::snapshot::FEAT_ACTION_BAR_TEN_SLOTS) {
            SLOTS
        } else {
            KEPT
        };
        for slot in 0..stored {
            let at = input.at();
            let content = match input.u8()? {
                EMPTY => None,
                tag => Some(
                    Content::from_code(tag, input.u16()?)
                        .filter(|content| bar.slot_of(*content).is_none())
                        .ok_or_else(|| input.invalid("action bar slot", at))?,
                ),
            };
            bar.slots[slot] = content;
        }
        bar.hidden = read_rows(input, "action bar hidden power")?;
        bar.unhidden = read_rows(input, "action bar shown lower tier")?;
        bar.seen = decode_contents(input)?;
        let at = input.at();
        bar.filled = match input.u8()? {
            0 => false,
            1 => true,
            _ => return Err(input.invalid("action bar filled flag", at)),
        };
        Ok(bar)
    }
}

fn first_fill(bar: &mut Bar, sheet: &Sheet, rules: &Rules, hand: u8) {
    let known = force::known_powers(sheet);
    let attacks = powers(sheet, rules)
        .into_iter()
        .filter(|row| known.has(*row) && rules.hostile(*row) && !lower_tier(sheet, rules, *row));
    let feats = FeatLine::known_by(sheet).filter(|line| line.chosen_by(sheet, hand));
    let items = [Shelf::Grenade, Shelf::Medpac]
        .into_iter()
        .filter(|shelf| carries(sheet, *shelf));
    let contents = attacks
        .map(Content::Power)
        .chain(feats.map(Content::Feat))
        .chain(items.map(Content::Item));
    for content in contents {
        let Some(slot) = bar.first_empty() else {
            break;
        };
        if bar.slot_of(content).is_none() {
            bar.slots[slot] = Some(content);
        }
    }
    see(bar, sheet);
    bar.filled = true;
}

fn learned(bar: &Bar, sheet: &Sheet) -> bool {
    let known_powers = force::known_powers(sheet);
    let mut powers = known_powers.0.iter().zip(bar.seen.powers.0);
    powers.any(|(known, seen)| known & !seen != 0)
        || FeatLine::known_by(sheet).any(|line| !bar.seen.has(Content::Feat(line)))
}

fn place_learned(bar: &mut Bar, sheet: &Sheet, rules: &Rules) {
    let known = force::known_powers(sheet);
    let new_powers: Vec<u16> = powers(sheet, rules)
        .into_iter()
        .filter(|row| known.has(*row) && !bar.seen.has(Content::Power(*row)))
        .filter(|row| rules.hostile(*row))
        .collect();
    for row in new_powers {
        let content = Content::Power(row);
        if bar.slot_of(content).is_some() {
            continue;
        }
        let lower = rules.prerequisites.get(&row).into_iter().flatten();
        let replaced = lower
            .flatten()
            .find_map(|needs| bar.slot_of(Content::Power(*needs)));
        if let Some(slot) = replaced.or_else(|| bar.first_empty()) {
            bar.slots[slot] = Some(content);
        }
    }
    if sheet.powers == Rows::default() {
        let new_feats: Vec<FeatLine> = FeatLine::known_by(sheet)
            .filter(|line| !bar.seen.has(Content::Feat(*line)))
            .collect();
        for line in new_feats {
            if let Some(slot) = bar.first_empty() {
                bar.slots[slot] = Some(Content::Feat(line));
            }
        }
    }
    see(bar, sheet);
}

fn see(bar: &mut Bar, sheet: &Sheet) {
    for row in force::known_powers(sheet).rows() {
        bar.seen.insert(Content::Power(row));
    }
    for line in FeatLine::known_by(sheet) {
        bar.seen.insert(Content::Feat(line));
    }
}

fn write_rows<const WORDS: usize>(rows: &Rows<WORDS>, out: &mut Writer) {
    out.u16(rows.rows().count() as u16);
    for row in rows.rows() {
        out.u16(row);
    }
}

fn read_rows<const WORDS: usize>(
    input: &mut Reader,
    what: &'static str,
) -> Result<Rows<WORDS>, DecodeError> {
    let mut rows = Rows::default();
    let mut last = None;
    for _ in 0..input.u16()? {
        let at = input.at();
        let row = input.u16()?;
        if row >= Rows::<WORDS>::ROWS || last.is_some_and(|last| row <= last) {
            return Err(input.invalid(what, at));
        }
        rows.insert(row);
        last = Some(row);
    }
    Ok(rows)
}
