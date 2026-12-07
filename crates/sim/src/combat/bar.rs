//! The action bar's stored state. The bar has ten slots, and the player
//! puts Force powers, items, mines, feat attacks and stealth mode in them.
//! The bar also keeps which powers the player hid from the power wheel,
//! which lower tiers the player chose to show on it, and what the bar's
//! own fill has already considered. The bar is kept on the character
//! sheet (`Sheet::bar`), so it travels in snapshots and saves.
//!
//! Every set here is a set of bits, so the sheet stays `Copy`.
//!
//! The module also lists what a character can put on the bar
//! (`assignable`) and what the power wheel shows (`wheel`), and fills the
//! bar on its own (`Bar::settle`):
//!
//! - The first fill puts the character's attack powers in the first four
//!   slots, then the feat attacks the weapon in hand chooses among (none
//!   for a single blade, `FeatLine::chosen_by`), then
//!   grenades, then medpacs, until the four slots are full. An attack power
//!   that is a lower tier of another power the character knows is left out.
//! - Each later fill looks only at the powers and feat attacks the
//!   character learned since the fill before. A new attack power takes the
//!   slot of the lower tier it follows, if that tier is on the bar.
//!   Otherwise it takes the first empty slot of the four. A new feat attack
//!   takes the first empty slot of the four only when the character knows
//!   no Force powers. Nothing else changes a slot.
//! - A device the party carries, such as the Sonic Emitter, goes in the
//!   first empty slot of the whole bar the first time the party carries it
//!   (`Bar::place_devices`).
//! - The wheel lists offensive powers, defensive powers (`Group`),
//!   medpacs, grenades, stims, energy shields, mines, stealth mode and the
//!   feat attacks that fit the weapon in hand, in that order. It leaves out
//!   the powers the player hid and the lower tiers the player did not
//!   choose to show. It leaves out everything else that is on the bar too.
//!   An item kind is the exception. It stays on the wheel while the
//!   character carries any item of it, even when it is on the bar.

use std::collections::BTreeMap;

use crate::combat::force;
use crate::combat::items::Shelf;
use crate::combat::picks;
use crate::combat::sheet::{Rows, Sheet, feats, flags, skills};
use crate::combat::spells;
use crate::script::Library;
use crate::wire::{DecodeError, Reader, Writer};

/// How many slots the bar has.
pub const SLOTS: usize = 10;
/// How many slots, counted from the first, the HUD always shows. It shows
/// a slot after them only while that slot or a later one holds something.
pub const KEPT: usize = 6;
/// How many slots, counted from the first, the game fills on its own.
pub const FILLED: usize = 4;

/// A set of `spells.2da` rows, as wide as the sheet's known powers
/// (`Sheet::powers`).
use crate::combat::sheet::Powers;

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

    /// The line's `feat.2da` rows, lowest tier first.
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

    /// The line feat `row` is a rank of, if it is one of these lines.
    pub fn of(row: u16) -> Option<FeatLine> {
        FeatLine::ALL
            .into_iter()
            .find(|line| line.rows().contains(&row))
    }

    /// Whether blades and empty hands use the line. A gun uses the others.
    fn melee(self) -> bool {
        matches!(
            self,
            FeatLine::PowerAttack
                | FeatLine::CriticalStrike
                | FeatLine::Flurry
                | FeatLine::ShieldBreaker
        )
    }

    /// The highest `feat.2da` row of the line that `sheet` has.
    pub fn known(self, sheet: &Sheet) -> Option<u16> {
        self.rows()
            .iter()
            .rev()
            .copied()
            .find(|row| sheet.knows(*row))
    }

    /// Whether the weapon in `hand` can use the line (`combat::picks`). A
    /// gun uses the gun lines. Two blades, a double-bladed weapon, a stun
    /// baton and empty hands use the melee lines. A single blade uses the
    /// melee lines too, and each one switches it to its style
    /// (`Picks::switches_to`).
    pub fn fits(self, sheet: &Sheet, hand: u8) -> bool {
        self.chosen_by(sheet, hand) || (self.melee() && picks::single_blade(sheet, hand))
    }

    /// Whether the weapon in `hand` chooses the line as the feat attack it
    /// carries: `fits` but for a single blade. The bar's first fill puts
    /// only these on the bar.
    fn chosen_by(self, sheet: &Sheet, hand: u8) -> bool {
        picks::chooses_melee(sheet, hand) == Some(self.melee())
    }

    /// The lines `sheet` knows, in `ALL`'s order.
    fn known_by(sheet: &Sheet) -> impl Iterator<Item = FeatLine> + '_ {
        Self::ALL
            .into_iter()
            .filter(|line| line.known(sheet).is_some())
    }
}

/// What the lists and the fill need to know beyond the sheet. The caller
/// builds it when it needs them, most simply with `Rules::with`.
pub struct Rules<'a> {
    /// Whether the power of a `spells.2da` row is used on an enemy
    /// (`hostilesetting`). A power that is not is a defensive power.
    pub hostile: &'a dyn Fn(u16) -> bool,
    /// The powers each power needs before it can be learned
    /// (`Classes::prerequisites`).
    pub prerequisites: &'a BTreeMap<u16, [Option<u16>; 2]>,
    /// The level's scripts. Without them, a power that only its impact
    /// script casts is not listed (`force::choices`).
    pub library: Option<&'a Library>,
    /// The game whose rules feats follow (`passive::Game`).
    pub game: crate::combat::passive::Game,
    /// Whether the party carries a mine kit.
    pub mines: bool,
    /// The `spells.2da` rows of the devices the party carries
    /// (`inventory::devices`), lowest first.
    pub devices: &'a [u16],
}

impl Rules<'_> {
    /// Runs `run` with the rules of `library`. With a library, the `spells.2da`
    /// row of each power says whether it is used on an enemy. That covers a
    /// scripted power too. Without a library (the combat arena, the proving
    /// ground) the powers are Jedi Academy's, and no mod gives a row a
    /// shape (`force::Shapes::none`). A power is then used on an enemy
    /// unless `force::on_own_side` says otherwise, and each tier of a chain
    /// needs the tier below it. `mines` and
    /// `devices` say what the party carries (`Rules::mines`,
    /// `Rules::devices`).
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

    /// Whether the power of `row` is used on an enemy. Pull has no row of
    /// its own in `spells.2da`, so it is used as Push is (`force::data_row`).
    pub fn hostile(&self, row: u16) -> bool {
        (self.hostile)(force::data_row(row))
    }

    /// The wheel's group of `content`.
    pub fn group(&self, content: Content) -> Group {
        match content {
            Content::Power(row) if self.hostile(row) => Group::Offensive,
            Content::Power(_) => Group::Defensive,
            Content::Item(_) | Content::Device(_) => Group::Items,
            Content::Mine | Content::Stealth | Content::Feat(_) => Group::Other,
        }
    }
}

/// The groups of the wheel's entries, in the wheel's order. A power used on
/// an enemy (`spells.2da` `hostilesetting`, `Rules::hostile`) is
/// offensive. Every other power is defensive.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Group {
    Offensive,
    Defensive,
    /// The item kinds.
    Items,
    /// Mines, stealth mode and the feat attacks.
    Other,
}

/// The powers each power needs where no game data says so: each tier of a
/// first-party chain (`force::Shapes::none`) needs the rows of the tier below
/// it, at most two. Without game data no mod gives a row a shape.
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

/// The item kinds, in the order the wheel lists them.
const SHELVES: [Shelf; 5] = [
    Shelf::Medpac,
    Shelf::Grenade,
    Shelf::Launcher,
    Shelf::Stim,
    Shelf::Shield,
];

/// Whether `sheet` carries at least one item of kind `shelf`.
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

/// The powers `sheet` can put on the bar, in the order the power key
/// cycles them (`force::choices`).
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

/// What `sheet` can use other than powers and feat attacks, in the wheel's
/// order. These are the item kinds it carries, mines while the party
/// carries a kit and the character has a rank in Demolitions, and stealth
/// mode while it wears a stealth field generator and has a rank in
/// Stealth.
fn others<'a>(sheet: &'a Sheet, rules: &Rules) -> impl Iterator<Item = Content> + 'a {
    let items = SHELVES
        .into_iter()
        .filter(|shelf| carries(sheet, *shelf))
        .map(Content::Item);
    let mines = rules.mines && sheet.skills[skills::DEMOLITIONS] > 0;
    let stealth = sheet.skills[skills::STEALTH] > 0
        && (sheet.flags & flags::STEALTH_UNIT != 0
            || crate::combat::passive::stealth_without_unit(&sheet.feats, rules.game));
    items
        .chain(mines.then_some(Content::Mine))
        .chain(stealth.then_some(Content::Stealth))
}

/// Everything the character could put on the bar, in the setup screen's
/// order: every power it can cast, the feat attacks it knows, the item
/// kinds it carries, mines, stealth mode and the devices the party carries.
/// Only the bar takes a device. The power wheel never lists one, because a
/// device such as the Sonic Emitter is used in one place of the game only.
pub fn assignable(sheet: &Sheet, rules: &Rules) -> Vec<Content> {
    powers(sheet, rules)
        .into_iter()
        .map(Content::Power)
        .chain(FeatLine::known_by(sheet).map(Content::Feat))
        .chain(others(sheet, rules))
        .chain(rules.devices.iter().copied().map(Content::Device))
        .collect()
}

/// The wheel's entries (see the module documentation), by their group
/// (`Rules::group`). Within a group they keep the game's order. An item
/// kind stays on the wheel, even when it is on the bar, when `carried`
/// says the character carries any item of that kind. The caller decides
/// this, since the items the character can pick from are in the party's
/// goods, not in the sheet.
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
    let mut listed: Vec<Content> = powers(sheet, rules)
        .into_iter()
        .filter(|row| !bar.hidden(sheet, rules, *row))
        .map(Content::Power)
        .chain(others(sheet, rules))
        .chain(feats.map(Content::Feat))
        .filter(kept)
        .collect();
    listed.sort_by_key(|content| rules.group(*content));
    listed
}

/// What a slot of the bar holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Content {
    /// A Force power, by its `spells.2da` row.
    Power(u16),
    /// The items of one kind (`combat::items::Shelf`).
    Item(Shelf),
    Mine,
    Feat(FeatLine),
    Stealth,
    /// A device the party carries (`inventory::device_row`), by the
    /// `spells.2da` row it casts.
    Device(u16),
}

/// How many bits `Contents::others` uses: one for each item kind, one for
/// mines, one for each feat line and one for stealth mode.
const OTHER_BITS: usize = Shelf::ALL.len() + 1 + FeatLine::ALL.len() + 1;

/// The tag a slot's bytes start with when the slot is empty.
const EMPTY: u8 = 0;
/// The tag of a device (`Content::Device`).
const DEVICE: u8 = 6;

/// Whether a snapshot of `versions` holds devices on the bar.
fn holds_devices(versions: crate::wire::Versions) -> bool {
    versions.snapshot >= crate::since::snapshot::FIX_SONIC_EMITTER_BAR.1
}

/// Whether a snapshot of `versions` holds wrist launcher slots on the bar.
fn holds_launcher(versions: crate::wire::Versions) -> bool {
    versions.snapshot >= crate::since::snapshot::DISCORD_COMBAT_FORCE_RULES_2026_12_05.1
}

impl Content {
    /// Its bytes: a tag (1 to 6, by kind) and a value (the power's or the
    /// device's row, the item kind's or feat line's place in its list, or
    /// 0). An empty slot is the tag `EMPTY` alone.
    pub(crate) fn code(self) -> (u8, u16) {
        match self {
            Content::Power(row) => (1, row),
            Content::Item(shelf) => (2, shelf as u16),
            Content::Mine => (3, 0),
            Content::Feat(line) => (4, line as u16),
            Content::Stealth => (5, 0),
            Content::Device(row) => (DEVICE, row),
        }
    }

    pub(crate) fn from_code(tag: u8, value: u16) -> Option<Content> {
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

    /// Where a `Contents` keeps it. A power and a device are kept by their
    /// rows, each in a set of its own. Anything else is kept by its bit
    /// among the others, where the item kinds come first, then mines, the
    /// feat lines and stealth mode.
    fn bit(self) -> Bit {
        // Keep `MINE` at bit 4 (its pre-Launcher place) and `STEALTH` at
        // bit `4 + 1 + 6` (its pre-ShieldBreaker place) so older saves keep
        // their seen-bar bits intact.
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
enum Bit {
    Power(u16),
    Device(u16),
    Other(u16),
}

/// A set of bar contents, as bits. A power or a device past the last row
/// the sheet can know is never in it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Contents {
    powers: Powers,
    others: Rows<1>,
    /// The devices, by their `spells.2da` rows.
    devices: Powers,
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

    /// Writes the set as a snapshot of `versions` holds it. A snapshot
    /// older than devices on the bar holds no devices, and one older than
    /// the wrist launcher clears its bit.
    fn encode_as(&self, out: &mut Writer, versions: crate::wire::Versions) {
        write_rows(&self.powers, out);
        let mut others = self.others;
        if !holds_launcher(versions)
            && let Bit::Other(bit) = Content::Item(Shelf::Launcher).bit()
        {
            others.remove(bit);
        }
        write_rows(&others, out);
        if holds_devices(versions) {
            write_rows(&self.devices, out);
        }
    }

    fn decode(input: &mut Reader) -> Result<Contents, DecodeError> {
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
}

/// The action bar (see the module documentation).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Bar {
    pub(super) slots: [Option<Content>; SLOTS],
    /// The powers the player hid from the power wheel.
    pub(super) hidden: Powers,
    /// The lower tiers of powers the player chose to show on the wheel.
    pub(super) unhidden: Powers,
    /// What the bar's automatic fill has already considered.
    pub(super) seen: Contents,
    /// Whether the bar's first fill has run.
    pub(super) filled: bool,
}

impl Bar {
    pub fn slots(&self) -> &[Option<Content>; SLOTS] {
        &self.slots
    }

    /// How many slots the HUD shows, counted from the first: the first
    /// `KEPT`, and the slots after them up to the last one that holds
    /// something.
    pub fn shown(&self) -> usize {
        let last = self.slots.iter().rposition(Option::is_some);
        last.map_or(KEPT, |last| (last + 1).max(KEPT))
    }

    /// The slot that holds `content`, if one does.
    pub fn slot_of(&self, content: Content) -> Option<usize> {
        self.slots.iter().position(|slot| *slot == Some(content))
    }

    /// Puts `content` in `slot`. If `content` is in another slot, the two
    /// slots swap their contents. A slot past the bar's end is refused,
    /// and the bar does not change.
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

    /// Empties `slot`. A slot past the bar's end is refused.
    pub fn clear(&mut self, slot: usize) -> bool {
        self.slots.get_mut(slot).map(|held| *held = None).is_some()
    }

    /// Remaps every `spells.2da` row held on this bar (`slots`, `hidden`,
    /// `unhidden`, `seen.powers`, `seen.devices`). The boolean passed to `map`
    /// is `true` for active bar slots so callers can report removed powers
    /// without duplicating warnings from historical `seen` bits.
    pub(crate) fn remap_powers(&mut self, map: &mut impl FnMut(u16, bool) -> Option<u16>) {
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

    /// Whether the wheel leaves out the power of `row`. It does when the
    /// player hid the power, or when the power is a lower tier the player
    /// did not choose to show.
    pub fn hidden(&self, sheet: &Sheet, rules: &Rules, row: u16) -> bool {
        self.hidden.has(row) || (lower_tier(sheet, rules, row) && !self.unhidden.has(row))
    }

    /// Hides the power of `row` from the wheel, or shows it again. A lower
    /// tier is hidden by default, so showing one keeps it among the shown
    /// lower tiers, and hiding one takes it out of them.
    pub fn hide(&mut self, sheet: &Sheet, rules: &Rules, row: u16, hide: bool) {
        match (lower_tier(sheet, rules, row), hide) {
            (true, true) => self.unhidden.remove(row),
            (true, false) => {
                self.unhidden.insert(row);
                self.hidden.remove(row);
            }
            (false, true) => self.hidden.insert(row),
            (false, false) => self.hidden.remove(row),
        }
    }

    /// Fills the bar on its own (see the module documentation): the first
    /// fill once, then the powers and feat attacks learned since the fill
    /// before. `hand` is the hand whose weapon the first fill fits feat
    /// attacks to. Whether the bar changed.
    pub fn settle(&mut self, sheet: &Sheet, rules: &Rules, hand: u8) -> bool {
        let before = *self;
        if !self.filled {
            self.first_fill(sheet, rules, hand);
        } else if self.learned(sheet) {
            self.place_learned(sheet, rules);
        }
        *self != before
    }

    /// Puts each of `devices` (`spells.2da` rows) that the bar has not seen
    /// before in the first empty slot of the whole bar, and marks it as
    /// seen. A device the player later takes off the bar stays off. When
    /// every slot is full, the device is only marked as seen, and the
    /// player can still put it on the bar from the setup screen. Whether
    /// the bar changed.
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

    fn first_fill(&mut self, sheet: &Sheet, rules: &Rules, hand: u8) {
        let known = force::known_powers(sheet);
        let attacks = powers(sheet, rules).into_iter().filter(|row| {
            known.has(*row) && rules.hostile(*row) && !lower_tier(sheet, rules, *row)
        });
        let feats = FeatLine::known_by(sheet).filter(|line| line.chosen_by(sheet, hand));
        let items = [Shelf::Grenade, Shelf::Medpac]
            .into_iter()
            .filter(|shelf| carries(sheet, *shelf));
        let contents = attacks
            .map(Content::Power)
            .chain(feats.map(Content::Feat))
            .chain(items.map(Content::Item));
        for content in contents {
            let Some(slot) = self.first_empty() else {
                break;
            };
            if self.slot_of(content).is_none() {
                self.slots[slot] = Some(content);
            }
        }
        self.see(sheet);
        self.filled = true;
    }

    /// Whether `sheet` knows a power or a feat attack the fill has not seen.
    fn learned(&self, sheet: &Sheet) -> bool {
        let known_powers = force::known_powers(sheet);
        let mut powers = known_powers.0.iter().zip(self.seen.powers.0);
        powers.any(|(known, seen)| known & !seen != 0)
            || FeatLine::known_by(sheet).any(|line| !self.seen.has(Content::Feat(line)))
    }

    fn place_learned(&mut self, sheet: &Sheet, rules: &Rules) {
        let known = force::known_powers(sheet);
        let new_powers: Vec<u16> = powers(sheet, rules)
            .into_iter()
            .filter(|row| known.has(*row) && !self.seen.has(Content::Power(*row)))
            .filter(|row| rules.hostile(*row))
            .collect();
        for row in new_powers {
            let content = Content::Power(row);
            if self.slot_of(content).is_some() {
                continue;
            }
            let lower = rules.prerequisites.get(&row).into_iter().flatten();
            let replaced = lower
                .flatten()
                .find_map(|needs| self.slot_of(Content::Power(*needs)));
            if let Some(slot) = replaced.or_else(|| self.first_empty()) {
                self.slots[slot] = Some(content);
            }
        }
        if sheet.powers == Rows::default() {
            let new_feats: Vec<FeatLine> = FeatLine::known_by(sheet)
                .filter(|line| !self.seen.has(Content::Feat(*line)))
                .collect();
            for line in new_feats {
                if let Some(slot) = self.first_empty() {
                    self.slots[slot] = Some(Content::Feat(line));
                }
            }
        }
        self.see(sheet);
    }

    /// The first empty slot of those the fill uses.
    fn first_empty(&self) -> Option<usize> {
        self.slots[..FILLED].iter().position(Option::is_none)
    }

    /// Marks every power and feat attack `sheet` knows as seen by the fill.
    fn see(&mut self, sheet: &Sheet) {
        for row in force::known_powers(sheet).rows() {
            self.seen.insert(Content::Power(row));
        }
        for line in FeatLine::known_by(sheet) {
            self.seen.insert(Content::Feat(line));
        }
    }

    pub(crate) fn encode(&self, out: &mut Writer) {
        self.encode_as(out, crate::wire::Versions::THIS_BUILD);
    }

    /// Writes the bar as a snapshot of `versions` holds it. A snapshot
    /// older than the ten slots holds the first `KEPT` slots only.
    pub(crate) fn encode_as(&self, out: &mut Writer, versions: crate::wire::Versions) {
        let ten = versions.snapshot >= crate::since::snapshot::FEAT_ACTION_BAR_TEN_SLOTS.1;
        let stored = if ten { SLOTS } else { KEPT };
        // A snapshot older than devices on the bar holds a device's slot
        // as an empty one.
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
        self.seen.encode_as(out, versions);
        out.u8(u8::from(self.filled));
    }

    pub(crate) fn decode(input: &mut Reader) -> Result<Bar, DecodeError> {
        let mut bar = Bar::default();
        // A snapshot older than the ten slots holds the first `KEPT` slots.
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
        bar.seen = Contents::decode(input)?;
        let at = input.at();
        bar.filled = match input.u8()? {
            0 => false,
            1 => true,
            _ => return Err(input.invalid("action bar filled flag", at)),
        };
        Ok(bar)
    }
}

/// Writes a set as how many rows it has, then each row, lowest first.
fn write_rows<const WORDS: usize>(rows: &Rows<WORDS>, out: &mut Writer) {
    out.u16(rows.rows().count() as u16);
    for row in rows.rows() {
        out.u16(row);
    }
}

/// Reads what `write_rows` wrote. A row past the set's end, or one that is
/// not above the row before it, is refused.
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
