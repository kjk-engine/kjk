//! Action bar stored state (`Bar`, `Content`, `Contents`, `FeatLine`, `Group`).

use crate::combat::items::Shelf;
use crate::combat::picks;
use crate::combat::sheet::{Powers, Rows, Sheet, feats};

/// How many slots the bar has.
pub const SLOTS: usize = 10;
/// How many slots, counted from the first, the HUD always shows.
pub const KEPT: usize = 6;
/// How many slots, counted from the first, the game fills on its own.
pub const FILLED: usize = 4;

/// Rule lookup hook implemented by `sim::combat::bar::Rules` so `Bar::hidden`
/// and `Bar::hide` stay inherent methods on `Bar` without pulling `Library`
/// into `sim_world`.
pub trait BarRules {
    fn is_lower_tier(&self, sheet: &Sheet, row: u16) -> bool;
}

/// A feat attack line the bar can hold.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum FeatLine {
    PowerAttack,
    CriticalStrike,
    Flurry,
    PowerBlast,
    RapidShot,
    SniperShot,
    ShieldBreaker,
}

impl FeatLine {
    pub const ALL: [FeatLine; 7] = [
        FeatLine::PowerAttack,
        FeatLine::CriticalStrike,
        FeatLine::Flurry,
        FeatLine::PowerBlast,
        FeatLine::RapidShot,
        FeatLine::SniperShot,
        FeatLine::ShieldBreaker,
    ];

    pub fn rows(self) -> &'static [u16] {
        match self {
            FeatLine::PowerAttack => &feats::POWER_ATTACK,
            FeatLine::CriticalStrike => &feats::CRITICAL_STRIKE,
            FeatLine::Flurry => &feats::FLURRY_RANKS,
            FeatLine::PowerBlast => &feats::POWER_BLAST,
            FeatLine::RapidShot => &feats::RAPID_SHOT,
            FeatLine::SniperShot => &feats::SNIPER_SHOT,
            FeatLine::ShieldBreaker => &[feats::SHIELD_BREAKER],
        }
    }

    pub fn of(row: u16) -> Option<FeatLine> {
        FeatLine::ALL
            .into_iter()
            .find(|line| line.rows().contains(&row))
    }

    #[inline]
    pub fn melee(self) -> bool {
        matches!(
            self,
            FeatLine::PowerAttack
                | FeatLine::CriticalStrike
                | FeatLine::Flurry
                | FeatLine::ShieldBreaker
        )
    }

    pub fn known(self, sheet: &Sheet) -> Option<u16> {
        self.rows()
            .iter()
            .rev()
            .copied()
            .find(|row| sheet.knows(*row))
    }

    pub fn fits(self, sheet: &Sheet, hand: u8) -> bool {
        self.chosen_by(sheet, hand) || (self.melee() && picks::single_blade(sheet, hand))
    }

    pub fn chosen_by(self, sheet: &Sheet, hand: u8) -> bool {
        picks::chooses_melee(sheet, hand) == Some(self.melee())
    }

    pub fn known_by(sheet: &Sheet) -> impl Iterator<Item = FeatLine> + '_ {
        Self::ALL
            .into_iter()
            .filter(|line| line.known(sheet).is_some())
    }
}

/// The groups of the wheel's entries, in the wheel's order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Group {
    Offensive,
    Defensive,
    Items,
    Other,
}

/// What a slot of the bar holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Content {
    Power(u16),
    Item(Shelf),
    Mine,
    Feat(FeatLine),
    Stealth,
    Device(u16),
}

/// How many bits `Contents::others` uses.
pub const OTHER_BITS: usize = Shelf::ALL.len() + 1 + FeatLine::ALL.len() + 1;
/// The tag a slot's bytes start with when the slot is empty.
pub const EMPTY: u8 = 0;
/// The tag of a device (`Content::Device`).
pub const DEVICE: u8 = 6;

impl Content {
    pub fn code(self) -> (u8, u16) {
        match self {
            Content::Power(row) => (1, row),
            Content::Item(shelf) => (2, shelf as u16),
            Content::Mine => (3, 0),
            Content::Feat(line) => (4, line as u16),
            Content::Stealth => (5, 0),
            Content::Device(row) => (DEVICE, row),
        }
    }

    pub fn from_code(tag: u8, value: u16) -> Option<Content> {
        let at = usize::from(value);
        match (tag, value) {
            (1, row) => Some(Content::Power(row)),
            (2, _) => Shelf::ALL.get(at).copied().map(Content::Item),
            (3, 0) => Some(Content::Mine),
            (4, _) => FeatLine::ALL.get(at).copied().map(Content::Feat),
            (5, 0) => Some(Content::Stealth),
            (DEVICE, row) => Some(Content::Device(row)),
            _ => None,
        }
    }

    pub fn bit(self) -> Bit {
        const MINE: u16 = 4;
        const STEALTH: u16 = MINE + 1 + 6;
        match self {
            Content::Power(row) => Bit::Power(row),
            Content::Device(row) => Bit::Device(row),
            Content::Item(Shelf::Launcher) => Bit::Other(STEALTH + 2),
            Content::Item(shelf) => Bit::Other(shelf as u16),
            Content::Mine => Bit::Other(MINE),
            Content::Feat(FeatLine::ShieldBreaker) => Bit::Other(STEALTH + 1),
            Content::Feat(line) => Bit::Other(MINE + 1 + line as u16),
            Content::Stealth => Bit::Other(STEALTH),
        }
    }
}

/// Where a `Contents` keeps a content (`Content::bit`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bit {
    Power(u16),
    Device(u16),
    Other(u16),
}

/// A set of bar contents, as bits.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Contents {
    pub powers: Powers,
    pub others: Rows<1>,
    pub devices: Powers,
}

impl Contents {
    pub fn insert(&mut self, content: Content) {
        match content.bit() {
            Bit::Power(row) => self.powers.insert(row),
            Bit::Device(row) => self.devices.insert(row),
            Bit::Other(bit) => self.others.insert(bit),
        }
    }

    pub fn has(&self, content: Content) -> bool {
        match content.bit() {
            Bit::Power(row) => self.powers.has(row),
            Bit::Device(row) => self.devices.has(row),
            Bit::Other(bit) => self.others.has(bit),
        }
    }
}

/// The action bar stored on [`Sheet::bar`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Bar {
    pub slots: [Option<Content>; SLOTS],
    pub hidden: Powers,
    pub unhidden: Powers,
    pub seen: Contents,
    pub filled: bool,
}

impl Bar {
    #[inline]
    pub fn slots(&self) -> &[Option<Content>; SLOTS] {
        &self.slots
    }

    #[inline]
    pub fn shown(&self) -> usize {
        let last = self.slots.iter().rposition(Option::is_some);
        last.map_or(KEPT, |last| (last + 1).max(KEPT))
    }

    #[inline]
    pub fn slot_of(&self, content: Content) -> Option<usize> {
        self.slots.iter().position(|slot| *slot == Some(content))
    }

    pub fn put(&mut self, slot: usize, content: Content) -> bool {
        if slot >= SLOTS {
            return false;
        }
        match self.slot_of(content) {
            Some(from) => self.slots.swap(from, slot),
            None => self.slots[slot] = Some(content),
        }
        true
    }

    pub fn clear(&mut self, slot: usize) -> bool {
        self.slots.get_mut(slot).map(|held| *held = None).is_some()
    }

    pub fn remap_powers(&mut self, map: &mut impl FnMut(u16, bool) -> Option<u16>) {
        let mut next_slots: [Option<Content>; SLOTS] = [None; SLOTS];
        for (idx, slot) in self.slots.iter().enumerate() {
            let mapped = match slot {
                Some(Content::Power(row)) => map(*row, true).map(Content::Power),
                Some(Content::Device(row)) => map(*row, true).map(Content::Device),
                other => *other,
            };
            if let Some(content) = mapped
                && !next_slots.contains(&Some(content))
            {
                next_slots[idx] = Some(content);
            }
        }
        self.slots = next_slots;
        self.hidden = self.hidden.remap(|row| map(row, false));
        self.unhidden = self.unhidden.remap(|row| map(row, false));
        self.seen.powers = self.seen.powers.remap(|row| map(row, false));
        self.seen.devices = self.seen.devices.remap(|row| map(row, false));
    }

    pub fn hidden<R: BarRules>(&self, sheet: &Sheet, rules: &R, row: u16) -> bool {
        self.hidden.has(row) || (rules.is_lower_tier(sheet, row) && !self.unhidden.has(row))
    }

    pub fn hide<R: BarRules>(&mut self, sheet: &Sheet, rules: &R, row: u16, hide: bool) {
        match (rules.is_lower_tier(sheet, row), hide) {
            (true, true) => self.unhidden.remove(row),
            (true, false) => {
                self.unhidden.insert(row);
                self.hidden.remove(row);
            }
            (false, true) => self.hidden.insert(row),
            (false, false) => self.hidden.remove(row),
        }
    }

    pub fn place_devices(&mut self, devices: &[u16]) -> bool {
        let before = *self;
        for row in devices.iter().copied().filter(|row| *row < Powers::ROWS) {
            let content = Content::Device(row);
            if self.seen.has(content) {
                continue;
            }
            self.seen.insert(content);
            let empty = self.slots.iter().position(Option::is_none);
            if let Some(slot) = empty.filter(|_| self.slot_of(content).is_none()) {
                self.slots[slot] = Some(content);
            }
        }
        *self != before
    }

    #[inline]
    pub fn first_empty(&self) -> Option<usize> {
        self.slots[..FILLED].iter().position(Option::is_none)
    }
}
