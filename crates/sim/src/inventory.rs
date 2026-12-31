//! Items (I19): what each item template is (`ItemFacts`, read from its UTI
//! and `baseitems.2da` by the session), the game's templates by resref
//! (`Catalog`, on the authority with the scripts), the items a module's
//! objects start with (`Held`), the items in play (`Item`, script objects
//! kept with the scripts' state), what players see of them (`Goods`), a
//! store's terms and trades (`Terms`, `Trade`, `price`), and what the
//! equipped ones make of a character's sheet (`dress`).
//!
//! KOTOR's items are objects scripts make, move, equip and destroy; they
//! never stand in the world (a corpse's loot is a placeable's inventory).
//! The party carries one inventory, the leader's; every other character
//! and container its own. A character's sheet is what its class, level and
//! scores give (`undress`) and what its equipped items add: a weapon in
//! each hand, the body's armour defence and how much DEX may add to it,
//! and every equipped item's guards by damage type; its inventory the
//! items it carries to use in a fight (`combat::items`).

use std::collections::{BTreeMap, BTreeSet};

use crate::combat::Sheet;
use crate::combat::gear::Gear;
use crate::combat::items::{self, Carried};
use crate::combat::sheet::{DAMAGE_TYPES, Guards, Weapon};
use crate::shared::Shared;
use crate::wire::{DecodeError, Reader, Writer};

pub mod properties;
pub mod workshop;

pub use fmt_odyssey::{module_of, own_template, resref_of};
pub use properties::{Limit, Property, Upgrade};

/// `ItemFacts::slot_kinds`' mark for a lightsaber's colour crystal slot.
pub const COLOUR_SLOT: u8 = u8::MAX;

/// TSL's lightsaber crystal slots' kind (`upgradetypes.2da` row 0): the
/// one kind its bench fits whatever the item's upgrade level.
pub const CRYSTAL: u8 = 0;

/// An `itempropdef.2da` row set (`ItemFacts::rows`) in a digest.
fn write_rows(rows: u128, out: &mut Writer) {
    out.u64(rows as u64);
    out.u64((rows >> 64) as u64);
}

/// `INVENTORY_SLOT_*`: where an equipped item sits (an `Equip_ItemList`
/// struct id is `1 << slot`).
pub mod slots {
    pub const HEAD: u8 = 0;
    pub const BODY: u8 = 1;
    pub const HANDS: u8 = 3;
    pub const RIGHT_WEAPON: u8 = 4;
    pub const LEFT_WEAPON: u8 = 5;
    pub const LEFT_ARM: u8 = 7;
    pub const RIGHT_ARM: u8 = 8;
    pub const IMPLANT: u8 = 9;
    pub const BELT: u8 = 10;
    /// A creature's own weapons and hide (claws, bites, a droid's plating).
    pub const CREATURE_LEFT: u8 = 14;
    pub const CREATURE_RIGHT: u8 = 15;
    pub const CREATURE_BITE: u8 = 16;
    pub const CREATURE_ARMOUR: u8 = 17;
    /// TSL's second weapon set (`INVENTORY_SLOT_RIGHTWEAPON2`, `…LEFTWEAPON2`),
    /// in both games (a remaster liberty in KOTOR, which has one set): held
    /// ready, not in hand, until a swap (`script::items::State::switch_weapons`)
    /// exchanges it with the first.
    pub const RIGHT_WEAPON_2: u8 = 18;
    pub const LEFT_WEAPON_2: u8 = 19;
    /// How many slot numbers there are (`GetItemInSlot`'s range).
    pub const COUNT: u8 = 20;

    /// The weapon sets, each its right and left hand.
    pub const SETS: [[u8; 2]; 2] = [[RIGHT_WEAPON, LEFT_WEAPON], [RIGHT_WEAPON_2, LEFT_WEAPON_2]];

    /// The slot whose equip rules `slot` takes: the second set's hands take
    /// the first's (TSL's `CanEquipItem` reads masks `0x40000`, `0x80000` as
    /// `0x40010`, `0x80020`; `baseitems.2da` `equipableslots` names only the
    /// first set's), every other slot its own.
    pub fn rules(slot: u8) -> u8 {
        match slot {
            RIGHT_WEAPON_2 => RIGHT_WEAPON,
            LEFT_WEAPON_2 => LEFT_WEAPON,
            other => other,
        }
    }

    /// Whether a body whose `appearance.2da` row's `equipslotslocked` is
    /// `mask` (a bit for each slot, `1 << slot`) has `slot` locked: its
    /// player may neither fill nor empty it (TSL's equip screen draws it
    /// red and refuses to open it; scripts equip it all the same). A
    /// first-set hand locks its second-set hand too, as TSL's screen does.
    pub fn locked(mask: u32, slot: u8) -> bool {
        let bit = |slot: u8| 1u32.checked_shl(u32::from(slot)).unwrap_or(0);
        mask & (bit(slot) | bit(rules(slot))) != 0
    }

    /// Whether both weapon hands are locked (TSL's B4-D4 and Remote): a
    /// creature without usable weapon hands cannot ready grenades or use
    /// hand-operated consumables.
    pub fn hands_locked(mask: u32) -> bool {
        locked(mask, RIGHT_WEAPON) && locked(mask, LEFT_WEAPON)
    }

    /// Whether an item equipped in `slot` is worn, its properties in force:
    /// all but the second set's (TSL's `EquipItem` applies no item
    /// properties for slots `0x40000`, `0x80000`).
    pub fn worn(slot: u8) -> bool {
        !SETS[1].contains(&slot)
    }
}

/// An armour's part of a sheet: `baseitems.2da` `baseac`, and `dexbonus`
/// (the most DEX may add to defence; `None` uncapped).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Armour {
    pub defence: i8,
    pub dex_cap: Option<u8>,
}

impl Armour {
    /// No armour: nothing to defence, DEX uncapped.
    pub const NONE: Armour = Armour {
        defence: 0,
        dex_cap: None,
    };
}

/// The bit every lightsaber sets in `ItemFacts::force_item`: base item
/// `itemtype` 39 (double-bladed), 40 (short) and 41 (regular).
pub const SABER_FORCE_ITEM: u8 = 1 << 6;

/// What an item template is, as the sim uses it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemFacts {
    /// Lowercase resrefs; a module's own file's carries its module
    /// (`own_template`): several modules give the same resref an item of
    /// their own.
    pub template: String,
    pub tag: String,
    /// The tag as its data writes it, when that has capitals; empty
    /// otherwise: `GetTag` answers with it, as with an object's
    /// (`module::ObjectData::cased_tag`).
    pub cased_tag: String,
    /// `LocalizedName`'s strref (`u32::MAX`: none).
    pub name: u32,
    /// `baseitems.2da` row.
    pub base_item: u16,
    /// The template's stack, and the most one stack holds (`stacking`).
    pub stack: u16,
    pub stacking: u16,
    pub charges: u8,
    pub cost: u32,
    pub plot: bool,
    /// `INVENTORY_SLOT_*` bits it may be equipped in (`equipableslots`).
    pub slots: u32,
    /// As a weapon in hand, if combat knows it as one: its base item's
    /// (`bare`) with its properties in force.
    pub weapon: Option<Weapon>,
    pub bare: Option<Weapon>,
    /// As worn on the body, if armour.
    pub armour: Option<Armour>,
    /// Its own guards by damage type (immunity and vulnerability percent,
    /// resistance points).
    pub guards: Guards,
    /// Its properties in force that apply when it is worn
    /// (`properties::make`), which make its weapon, guards, `gear` and
    /// `limits`; and what it gives its wearer, who may wear it.
    pub properties: Vec<Property>,
    pub gear: Gear,
    pub limits: Vec<Limit>,
    /// The `itempropdef.2da` rows it has in force, as bits
    /// (`GetItemHasItemProperty`).
    pub rows: u128,
    /// What it casts when used (its Cast Spell property), if anything.
    pub spell: Option<ItemSpell>,
    /// Who may use it (`baseitems.2da` `droidorhuman`): droids only
    /// (`Some(true)`), all but droids (`Some(false)`), or anyone.
    pub droids: Option<bool>,
    /// The upgrades it takes (its properties with an `upgrade.2da` row the
    /// template has not fitted), by row.
    pub upgrades: Vec<Upgrade>,
    /// As an upgrade: its `upgrade.2da` row and kind (`upgradetype`).
    pub upgrade: Option<(u16, u8)>,
    /// TSL's upgrades: its `UpgradeLevel` (as a host, the most an upgrade
    /// fitted may have; as an upgrade, what it asks), and as a host its
    /// slots' kinds (`upgradetypes.2da` rows, `COLOUR_SLOT` for a
    /// lightsaber's colour crystal), by its base item's `itemtype`.
    pub upgrade_level: u8,
    pub slot_kinds: Vec<u8>,
    /// TSL's upgrade items its template has in its slots (`UpgradeSlotN`),
    /// by template, empty for none: an item made of it starts with them
    /// (`Item::fitted`).
    pub parts: Vec<String>,
    /// A colour crystal: the lightsabers of its colour, one for each kind
    /// of hilt, by template, in `upcrystals.2da`'s column order (short,
    /// long, double; `ItemFacts::hilt`). A column the row leaves blank is
    /// an empty string, so each template keeps its column's place.
    pub recolours: Vec<String>,
    /// Its Security bonus (a security spike's `ThievesTools` property);
    /// 0 for none.
    pub tools: u8,
    /// The feats one must have to equip it (`baseitems.2da` `reqfeat0` to
    /// `reqfeat4`: proficiencies, implant levels, Jedi Defense for robes).
    pub needs: Vec<u16>,
    /// The `traps.2da` row it lays (property 46 `Trap`'s subtype), if a
    /// trap kit.
    pub trap: Option<u8>,
    /// A stealth field generator (`baseitems.2da` `itemtype` 44: base item
    /// 88 `Stealth_Unit`): worn, stealth mode may be turned on.
    pub stealth_unit: bool,
    /// An energy shield (`baseitems.2da` `itemtype` 20: base item 46
    /// `Forearm_Bands`, the shields' row): the one item TSL's duels may
    /// allow (`FORFEIT_NO_ITEM_BUT_SHIELD`, `script::party::forfeit::using`).
    pub shield: bool,
    /// TSL's wrist launcher (`baseitems.2da` `itemtype` 48: base item 91
    /// `Wrist_Launcher`): worn, grenades are fired and rockets and darts
    /// usable (`gear::traits::WRIST_LAUNCHER`).
    pub launcher: bool,
    /// A datapad (`baseitems.2da` `itemtype` 24).
    pub datapad: bool,
    /// The bit it sets, worn in any slot, in the mask that Force powers are
    /// checked against (`Gear::force_items`): its base item's `itemtype`
    /// as both games' executables read it (`session::items`). 0 for an
    /// item that bars and allows no power.
    pub force_item: u8,
}

impl ItemFacts {
    /// Whether a combat mode that replaces `items.combat` takes this item's use
    /// into its own queue: a medpac, a stim, a shield, a grenade or another
    /// item of a known kind (`items::use_of`). The engine uses every other
    /// item itself, such as a plot device or a mine.
    pub fn used_by_combat_mode(&self) -> bool {
        !self.plot
            && self.trap.is_none()
            && (self.spell).is_some_and(|spell| items::use_of(spell.row).is_some())
    }

    fn digest(&self, out: &mut Writer) {
        out.string(&self.template);
        out.string(&self.tag);
        out.u32(self.name);
        out.u16(self.base_item);
        out.u16(self.stack);
        out.u16(self.stacking);
        out.u8(self.charges);
        out.u32(self.cost);
        out.u8(u8::from(self.plot));
        out.u32(self.slots);
        crate::wire::write_fixed(
            out,
            self.weapon.as_ref(),
            &Weapon::UNARMED,
            crate::combat::sheet::encode_weapon,
        );
        let armour = self.armour.unwrap_or(Armour::NONE);
        out.u8(u8::from(self.armour.is_some()));
        out.i8(armour.defence);
        out.u8(armour.dex_cap.unwrap_or(u8::MAX));
        for immunity in self.guards.immunity {
            out.i8(immunity);
        }
        out.bytes(&self.guards.resist);
        out.u16(self.spell.map_or(u16::MAX, |spell| spell.row));
        // Only an item that casts lists its cost, so a catalog without
        // keeps its digest.
        if let Some(spell) = self.spell {
            out.string("cost");
            out.u8(spell.cost);
        }
        if let Some(droids) = self.droids {
            out.string("droids");
            out.u8(u8::from(droids));
        }
        // Only upgradable gear, upgrades and colour crystals list these.
        if !self.upgrades.is_empty() {
            out.string("upgrades");
            out.u32(self.upgrades.len() as u32);
            for upgrade in &self.upgrades {
                upgrade.encode(out);
            }
        }
        if let Some((row, kind)) = self.upgrade {
            out.string("upgrade");
            out.u16(row);
            out.u8(kind);
        }
        if self.upgrade_level != 0 || !self.slot_kinds.is_empty() {
            out.string("level");
            out.u8(self.upgrade_level);
            out.section(&self.slot_kinds);
            for part in &self.parts {
                out.string(part);
            }
        }
        if !self.recolours.is_empty() {
            out.string("recolours");
            for template in &self.recolours {
                out.string(template);
            }
        }
        // Only a tool lists it, so a catalog without keeps its digest.
        if self.tools != 0 {
            out.string("tools");
            out.u8(self.tools);
        }
        // Likewise its other properties, a kit's trap, a stealth unit and a
        // shield.
        if !self.properties.is_empty() || self.rows != 0 {
            out.string("properties");
            out.u32(self.properties.len() as u32);
            for property in &self.properties {
                property.encode(out);
            }
            write_rows(self.rows, out);
            if let Some(bare) = &self.bare {
                crate::combat::sheet::encode_weapon(bare, out);
            }
        }
        if let Some(row) = self.trap {
            out.string("trap");
            out.u8(row);
        }
        if self.stealth_unit {
            out.string("stealth");
        }
        if self.shield {
            out.string("shield");
        }
        if self.launcher {
            out.string("launcher");
        }
        if self.force_item != 0 {
            out.string("force item");
            out.u8(self.force_item);
        }
        if !self.cased_tag.is_empty() {
            out.string("cased");
            out.string(&self.cased_tag);
        }
        if !self.needs.is_empty() {
            out.string("needs");
            out.u32(self.needs.len() as u32);
            for feat in &self.needs {
                out.u16(*feat);
            }
        }
    }

    /// Its tag as `GetTag` gives it: as its data writes it.
    pub fn written_tag(&self) -> &str {
        crate::module::written(&self.tag, &self.cased_tag)
    }

    /// How many uses one of it with `stack` and `charges` has left
    /// (`ItemSpell::cost`): its stack, its charges over what a use takes,
    /// or no end (`u16::MAX`); none without a spell.
    pub fn uses_left(&self, stack: u16, charges: u8) -> u16 {
        match self.spell.map(ItemSpell::cost) {
            Some(Cost::One) => stack,
            Some(Cost::Charges(each)) => u16::from(charges / each.max(1)),
            Some(Cost::Free) => u16::MAX,
            None => 0,
        }
    }

    /// Whether one held so (worn, or carried: `worn`) may be used: one that
    /// is worn in a slot only while worn (a droid's shield).
    pub fn ready(&self, worn: bool) -> bool {
        worn || self.slots == 0
    }

    /// For a lightsaber, the place in a colour crystal's `recolours` (the
    /// `upcrystals.2da` column) of the lightsaber it makes of this one: 0
    /// for a short lightsaber, 1 for a regular one, 2 for a double-bladed
    /// one. `None` for an item that is no lightsaber.
    ///
    /// Both games pick the column by the hilt's base item `itemtype`: 40
    /// for short, 41 for regular and 39 for double-bladed. Those three are
    /// the item types that set `SABER_FORCE_ITEM`. The base item rows of
    /// the three kinds differ in `weaponwield` and `weaponsize`, which is
    /// how this tells them apart: a double-bladed lightsaber is held with
    /// both hands (`build::DOUBLE`), and a short one is small
    /// (`build::SMALL`).
    pub fn hilt(&self) -> Option<usize> {
        use crate::combat::sheet::build;
        let saber = self
            .bare
            .filter(|_| self.force_item & SABER_FORCE_ITEM != 0)?;
        Some(if saber.build & build::DOUBLE != 0 {
            2
        } else if saber.build & build::SMALL != 0 {
            0
        } else {
            1
        })
    }

    /// It with `more` properties in force besides its own: its weapon,
    /// guards, gear and limits made of them all (`properties::make`), and
    /// their rows.
    pub fn with(&self, more: &[Property], rows: u128) -> ItemFacts {
        let mut facts = self.clone();
        let all: Vec<Property> = self.properties.iter().chain(more).cloned().collect();
        let made = properties::make(self.bare, &all);
        facts.weapon = made.weapon;
        facts.guards = made.guards;
        facts.gear = made.gear;
        facts.limits = made.limits;
        facts.properties = all;
        facts.rows |= rows;
        facts
    }

    /// It made of its own properties in force (the session's reading).
    pub fn made(self) -> ItemFacts {
        self.with(&[], 0)
    }

    /// As an item's upgrades leave it: K1's `upgrades` fitted (rows as
    /// bits, `Item::upgrades`: its own properties of those rows) and TSL's
    /// `fitted` (`Item::fitted`: the upgrade items' properties, looked up
    /// as items in play are, in `catalog` else `known`: `facts_in_play`).
    pub fn fitted(
        &self,
        upgrades: u32,
        fitted: &[String],
        catalog: &Catalog,
        known: &BTreeMap<String, ItemFacts>,
    ) -> ItemFacts {
        let k1 = self
            .upgrades
            .iter()
            .filter(|upgrade| has_upgrade(upgrades, upgrade.row));
        let tsl = fitted
            .iter()
            .filter_map(|template| facts_in_play(catalog, known, template));
        let mut more = Vec::new();
        let mut rows = 0;
        for (properties, of) in k1
            .map(|upgrade| (&upgrade.properties, upgrade.rows))
            .chain(tsl.map(|part| (&part.properties, part.rows)))
        {
            more.extend(properties.iter().cloned());
            rows |= of;
        }
        if more.is_empty() && rows == 0 {
            return self.clone();
        }
        self.with(&more, rows)
    }

    /// Whether it has `itempropdef.2da` row `row` in force.
    pub fn has_row(&self, row: u8) -> bool {
        row < 128 && self.rows & 1 << row != 0
    }

    /// The upgrade of `upgrade.2da` row `row` it takes, if it takes it.
    pub fn takes(&self, row: u8) -> Option<&Upgrade> {
        self.upgrades.iter().find(|upgrade| upgrade.row == row)
    }

    /// Whether a character of race `race` may use it.
    pub fn fits(&self, race: u8) -> bool {
        self.droids
            .is_none_or(|droids| droids == (race == crate::combat::sheet::races::DROID))
    }

    /// The `spells.2da` row it casts that an item button may take, if one.
    /// A row the engine names (a grenade, a medpac, a shield, a stim:
    /// `combat::items::use_of`) is taken from any item. Any other row is
    /// taken only from an item that is equipped in a slot to be used, as
    /// the energy shields are. Such an item is activated where it is worn,
    /// and its row's impact script does what it does (`Use::Activated`).
    /// `kinds` checks the row's data before the button takes it.
    pub fn combat_row(&self) -> Option<u16> {
        self.spell
            .map(|spell| spell.row)
            .filter(|row| items::use_of(*row).is_some() || self.slots != 0)
    }
}

/// What a `spells.2da` row's data says to the item buttons (`kinds`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RowUse {
    /// The row names an impact script that the level has (`impactscript`).
    pub scripted: bool,
    /// An item casting the row uses it on the item's own user: the row is
    /// not used on a foe (`hostilesetting`), or the row says it is used on
    /// the user (`itemtargeting` 1, as the energy shields' rows do).
    pub on_user: bool,
}

/// An item's Cast Spell property (`itempropdef.2da` row 10): the
/// `spells.2da` row it casts and what a use costs (`cost`, its
/// `iprp_chargecost.2da` row).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ItemSpell {
    pub row: u16,
    pub cost: u8,
}

/// What one use of an item takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cost {
    /// One of its stack.
    One,
    /// Charges; the last spent, the item is gone.
    Charges(u8),
    /// Nothing (no charges a use, uses a day, unlimited).
    Free,
}

impl ItemSpell {
    /// `iprp_chargecost.2da`: 1 single use, 2 to 6 five to one charges a
    /// use, 7 none, 8 to 12 uses a day, 13 unlimited (0, random, as one).
    pub fn cost(self) -> Cost {
        match self.cost {
            2..=6 => Cost::Charges(7 - self.cost),
            7..=13 => Cost::Free,
            _ => Cost::One,
        }
    }
}

/// The facts of an item in play of template `template`: the module's
/// `catalog`'s, else those `known` keeps from the module the item came from
/// (a module's own template, carried out of it: `State::known`). Every
/// reader of an item in play looks it up so; a template asked of the
/// install (a store's stock, a script's `CreateItemOnObject`) asks the
/// catalog alone. An item named by a bare resref (one saved before a
/// module's own items carried its name) is that module's own as
/// `Catalog::get` finds it, after its module is left too: TSL's Hangar 25
/// control conduit, picked up in Peragus's fuel depot, still reads as the
/// conduit the hangar's console asks for by tag.
pub fn facts_in_play<'a>(
    catalog: &'a Catalog,
    known: &'a BTreeMap<String, ItemFacts>,
    template: &str,
) -> Option<&'a ItemFacts> {
    if let Some(facts) = catalog.get(template) {
        return Some(facts);
    }
    if known.is_empty() {
        return None;
    }
    known.get(template).or_else(|| {
        known
            .values()
            .find(|facts| resref_of(&facts.template) == template)
    })
}

/// Deterministic 64-bit FNV-1a hash for [`Catalog`] key lookups.
#[inline]
fn catalog_hash(key: &[u8]) -> usize {
    let mut h: u64 = 0xcbf29ce484222325;
    for &b in key {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x100000001b3);
    }
    h as usize
}

/// The item templates scripts may make, by lowercase resref: every one the
/// game has where the install lists them, else those its module's objects
/// carry and its scripts name. A module's own (`own_template`) is found by
/// its template and by its resref.
#[derive(Debug, Clone, Default)]
pub struct Catalog {
    /// Sorted by `ItemFacts::template` (same iteration order as a `BTreeMap`).
    items: Vec<ItemFacts>,
    /// Lookup entries `(key, item_index)` for both full template names and
    /// module-own resref aliases (module-own takes precedence).
    keys: Vec<(String, u32)>,
    /// Power-of-two open-addressed index into `keys` (`u32::MAX` = empty).
    table: Vec<u32>,
}

impl PartialEq for Catalog {
    fn eq(&self, other: &Self) -> bool {
        self.items == other.items
    }
}

impl Eq for Catalog {}

#[cfg(feature = "probes")]
impl ItemFacts {
    /// An item template with nothing to it but its name.
    pub fn plain(template: &str) -> ItemFacts {
        ItemFacts {
            template: template.into(),
            tag: template.into(),
            cased_tag: String::new(),
            name: u32::MAX,
            base_item: 0,
            stack: 1,
            stacking: 1,
            charges: 0,
            cost: 0,
            plot: false,
            slots: 0,
            weapon: None,
            bare: None,
            armour: None,
            guards: crate::combat::sheet::Guards::default(),
            properties: Vec::new(),
            gear: Default::default(),
            limits: Vec::new(),
            rows: 0,
            spell: None,
            droids: None,
            upgrades: Vec::new(),
            upgrade: None,
            upgrade_level: 0,
            slot_kinds: Vec::new(),
            parts: Vec::new(),
            recolours: Vec::new(),
            tools: 0,
            needs: Vec::new(),
            trap: None,
            stealth_unit: false,
            shield: false,
            launcher: false,
            datapad: false,
            force_item: 0,
        }
    }
}

impl Catalog {
    pub fn new(items: impl IntoIterator<Item = ItemFacts>) -> Catalog {
        let map: BTreeMap<String, ItemFacts> = items
            .into_iter()
            .map(|facts| (facts.template.clone(), facts))
            .collect();
        Self::from_map(map)
    }

    fn from_map(map: BTreeMap<String, ItemFacts>) -> Catalog {
        let items: Vec<ItemFacts> = map.into_values().collect();
        if items.is_empty() {
            return Catalog::default();
        }
        let mut by_key: BTreeMap<String, u32> = BTreeMap::new();
        for (idx, facts) in items.iter().enumerate() {
            by_key.insert(facts.template.clone(), idx as u32);
        }
        for (idx, facts) in items.iter().enumerate() {
            if module_of(&facts.template).is_some() {
                by_key.insert(resref_of(&facts.template).to_string(), idx as u32);
            }
        }
        let keys: Vec<(String, u32)> = by_key.into_iter().collect();
        let cap = (keys.len() * 2).max(8).next_power_of_two();
        let mask = cap - 1;
        let mut table = vec![u32::MAX; cap];
        for (entry_idx, (key, _)) in keys.iter().enumerate() {
            let mut slot = catalog_hash(key.as_bytes()) & mask;
            while table[slot] != u32::MAX {
                slot = (slot + 1) & mask;
            }
            table[slot] = entry_idx as u32;
        }
        Catalog { items, keys, table }
    }

    /// The facts of `template`: a resref names the module's own template
    /// of it first (its archives win over the shared ones).
    pub fn get(&self, template: &str) -> Option<&ItemFacts> {
        if self.table.is_empty() {
            return None;
        }
        let mask = self.table.len() - 1;
        let mut slot = catalog_hash(template.as_bytes()) & mask;
        loop {
            let entry = self.table[slot];
            if entry == u32::MAX {
                return None;
            }
            let (key, item_idx) = &self.keys[entry as usize];
            if key == template {
                return Some(&self.items[*item_idx as usize]);
            }
            slot = (slot + 1) & mask;
        }
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// Every template, by resref.
    pub fn iter(&self) -> impl Iterator<Item = &ItemFacts> {
        self.items.iter()
    }

    /// This catalog with `more`'s templates, which win over its own of the
    /// same name. A module's own template (`own_template`) takes the place
    /// of the shared template of its resref, which nothing can name while
    /// that module is played (`get`). The shared one is dropped, so a
    /// catalog is the same whether the shared templates were read through
    /// the module's archives, which hide it, or without them (the import
    /// step's, `session::imported`).
    pub fn with(self, more: Catalog) -> Catalog {
        let mut items: BTreeMap<String, ItemFacts> = self
            .items
            .into_iter()
            .map(|facts| (facts.template.clone(), facts))
            .collect();
        for facts in &more.items {
            if module_of(&facts.template).is_some() {
                items.remove(resref_of(&facts.template));
            }
        }
        for facts in more.items {
            items.insert(facts.template.clone(), facts);
        }
        Self::from_map(items)
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// The colour crystal that gives lightsaber template `saber` its
    /// colour (`ItemFacts::recolours`).
    pub fn crystal_of(&self, saber: &str) -> Option<&ItemFacts> {
        self.iter()
            .find(|crystal| crystal.recolours.iter().any(|made| made == saber))
    }

    /// The lightsaber template that colour crystal `crystal` makes of
    /// lightsaber `saber`, if it makes one. It is the template in the
    /// crystal's `upcrystals.2da` column for the kind of hilt `saber` has
    /// (`ItemFacts::hilt`), when this catalog has that template.
    ///
    /// The new lightsaber may be of another kind than `saber`. Both games
    /// make whatever template the column names, and mods use that: Edge
    /// of Darkness's DupliSaber hilts name one lightsaber in all three
    /// columns, which may be short, regular or double-bladed.
    ///
    /// A list that is not three long was read by an older kjk, which left
    /// out blank columns. Such a list comes from a store pack or a save
    /// written by that kjk. For it, the crystal makes its template of
    /// `saber`'s own base item, as the older kjk did.
    pub fn recolour<'a>(&self, crystal: &'a ItemFacts, saber: &ItemFacts) -> Option<&'a str> {
        if crystal.recolours.len() != 3 {
            return crystal
                .recolours
                .iter()
                .find(|template| {
                    self.get(template)
                        .is_some_and(|made| made.base_item == saber.base_item)
                })
                .map(String::as_str);
        }
        crystal
            .recolours
            .get(saber.hilt()?)
            .filter(|template| self.get(template).is_some())
            .map(String::as_str)
    }

    /// Every template's facts in one fixed encoding, for a digest.
    pub(crate) fn digest_into(&self, out: &mut Writer) {
        out.u32(self.items.len() as u32);
        for facts in &self.items {
            facts.digest(out);
        }
    }
}

pub use sim_world::object::{HeldItem as Held, StoreTerms as Terms};

/// A trade under way (`OpenStore`): the store, and the terms it trades on
/// with this player (the store's markup and markdown with the call's
/// bonuses).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Trade {
    pub store: u32,
    pub terms: Terms,
}

impl Trade {
    pub(crate) fn encode(&self, out: &mut Writer) {
        out.u32(self.store);
        self.terms.encode(out);
    }

    pub(crate) fn decode(input: &mut Reader) -> Result<Trade, DecodeError> {
        let store = input.u32()?;
        let markup = input.u32()? as i32;
        let markdown = input.u32()? as i32;
        let flags = input.u8()?;
        Ok(Trade {
            store,
            terms: Terms {
                markup,
                markdown,
                sells: flags & 1 != 0,
                buys: flags & 2 != 0,
            },
        })
    }
}

/// The bit of `upgrade.2da` row `row` in an item's upgrades fitted
/// (`Item::upgrades`); none for a row past its 32.
pub fn upgrade_bit(row: u8) -> Option<u32> {
    1u32.checked_shl(u32::from(row))
}

/// Whether upgrades `fitted` (`Item::upgrades`) hold row `row`.
pub fn has_upgrade(fitted: u32, row: u8) -> bool {
    upgrade_bit(row).is_some_and(|bit| fitted & bit != 0)
}

/// An item's value with its base item's `ChangeItemCost` multiplier: both
/// executables' `CSWSItem::GetCost` take the cost as a float by it, the
/// fraction cut off.
pub fn multiplied(cost: u32, multiplier: f32) -> u32 {
    (cost as f32 * multiplier) as u32
}

/// What `percent` of an item's value (its UTI's `Cost`, one of a stack)
/// comes to, in whole credits rounded down; nothing below nothing.
pub fn price(cost: u32, percent: i32) -> i32 {
    (i64::from(cost) * i64::from(percent.max(0)) / 100).min(i64::from(i32::MAX)) as i32
}

/// What every player sees of the items in play (`Snapshot::goods`, from
/// the authority's scripts): the party's gold; its items, carried and worn
/// by its members; the trades under way, by player id; and the stock of
/// the stores in them; the items lying on the area's floor, where each
/// lies (each among the items too). Items, trades and those lying in id
/// order.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Goods {
    pub gold: i32,
    pub items: Vec<(u32, Item)>,
    pub trades: Vec<(u32, Trade)>,
    pub floor: Vec<(u32, Lying)>,
    /// What `ChangeItemCost` multiplied the values of a base item's items by
    /// (`baseitems.2da` row, multiplier), in row order; the rest are 1.
    pub costs: Vec<(u16, f32)>,
    /// The facts of the items in play the module's catalog lacks, by
    /// template (`State::known`): every seat reads an item carried out of
    /// its module as the authority does (`Goods::facts`).
    pub known: BTreeMap<String, ItemFacts>,
    /// The module's containers that hold nothing (by object id, in order).
    /// A container's items are in `items` only while a seat holds it open,
    /// so this is how every seat tells an empty one: its name then says
    /// "Empty", as KOTOR 2's target menu shows it.
    pub empty: Vec<u32>,
    /// Lowercased templates previously carried by the party (`PARTY`),
    /// persisted across module transitions and saves so UI toasts (such as
    /// datapad previews) do not re-fire on re-acquisition (e.g. TSF locker).
    pub seen_templates: BTreeSet<String>,
    /// The credits of each player, by seat, when the project gives each of
    /// them their own (`[session.belongs_to]`). `gold` is not theirs then.
    pub purses: Vec<(u8, i32)>,
    /// The players who carry items for themselves, by seat. It is empty when
    /// the party shares its items (`script::mods::Shares`).
    pub packs: Vec<crate::script::mods::Purse>,
    /// The prices that mods made in the trades, in the place of the prices
    /// that follow from the stores' terms.
    pub offers: Vec<crate::script::quotes::Offer>,
}

/// The bit of the gold that says that purses and offers follow at the end.
const HAS_MORE: u32 = 1 << 31;

/// Where an item lies on an area's floor (`CreateItemOnFloor`): metres,
/// game space, facing `yaw` degrees. Its holder is the area.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Lying {
    pub at: [f32; 3],
    pub yaw: f32,
}

impl Lying {
    pub(crate) fn encode(&self, out: &mut Writer) {
        for v in self.at {
            out.f32(v);
        }
        out.f32(self.yaw);
    }

    pub(crate) fn decode(input: &mut Reader) -> Result<Lying, DecodeError> {
        Ok(Lying {
            at: [input.f32()?, input.f32()?, input.f32()?],
            yaw: input.f32()?,
        })
    }
}

impl Goods {
    /// The items `holder` carries (not worn), in id order.
    pub fn carried(&self, holder: u32) -> impl Iterator<Item = (u32, &Item)> {
        self.items
            .iter()
            .filter(move |(_, item)| item.holder == holder && item.slot.is_none())
            .map(|(id, item)| (*id, item))
    }

    /// The facts of item template `template` in play, `catalog` being the
    /// module's (`facts_in_play`).
    pub fn facts<'a>(&'a self, catalog: &'a Catalog, template: &str) -> Option<&'a ItemFacts> {
        facts_in_play(catalog, &self.known, template)
    }

    /// The trade player `player` has under way.
    pub fn trade(&self, player: u32) -> Option<Trade> {
        self.trades
            .iter()
            .find(|(of, _)| *of == player)
            .map(|(_, trade)| *trade)
    }

    /// The value of an item of base item `base` whose template costs `cost`
    /// (`multiplied` by its multiplier).
    pub fn value(&self, base: u16, cost: u32) -> u32 {
        self.costs
            .iter()
            .find(|(row, _)| *row == base)
            .map_or(cost, |(_, multiplier)| multiplied(cost, *multiplier))
    }

    /// The credits that the player of a seat has.
    pub fn credits(&self, seat: crate::input::Seat) -> i32 {
        let mut purses = self.purses.iter();
        let own = purses.find(|(of, _)| *of == seat.0);
        own.map_or(self.gold, |(_, gold)| *gold)
    }

    /// Who carries the items that `body`, a character of the party, uses:
    /// the party (`PARTY`), or the own character of its player
    /// (`script::State::pack_of`).
    pub fn pack_of(&self, body: u32) -> u32 {
        let its = self.packs.iter().find(|player| player.has(body));
        its.or(self.packs.first())
            .map_or(PARTY, |player| player.own)
    }

    /// The price of an item in the trade of `trader`, when mods made one.
    pub fn offer(&self, trader: u32, is_buying: bool, template: &str) -> Option<u32> {
        let mut offers = self.offers.iter();
        let offer = offers.find(|offer| {
            (offer.trader, offer.is_buying) == (trader, is_buying)
                && offer.template.eq_ignore_ascii_case(template)
        });
        offer.map(|offer| offer.price)
    }

    pub fn encode(&self, out: &mut Writer) {
        let has_more = !self.purses.is_empty() || !self.offers.is_empty() || !self.packs.is_empty();
        out.u32(self.gold as u32 | if has_more { HAS_MORE } else { 0 });
        out.u32(self.items.len() as u32);
        for (id, item) in &self.items {
            out.u32(*id);
            item.encode(out);
        }
        out.u32(self.trades.len() as u32);
        for (player, trade) in &self.trades {
            out.u32(*player);
            trade.encode(out);
        }
        out.u32(self.floor.len() as u32);
        for (id, lying) in &self.floor {
            out.u32(*id);
            lying.encode(out);
        }
        out.u32(self.costs.len() as u32);
        for (row, multiplier) in &self.costs {
            out.u16(*row);
            out.f32(*multiplier);
        }
        out.u32(self.known.len() as u32);
        for facts in self.known.values() {
            crate::pack::encode_item(facts, out);
        }
        out.u32(self.empty.len() as u32);
        for id in &self.empty {
            out.u32(*id);
        }
        out.u32(self.seen_templates.len() as u32);
        for template in &self.seen_templates {
            out.string(template);
        }
        if has_more {
            out.u8(self.purses.len() as u8);
            for (seat, gold) in &self.purses {
                out.u8(*seat);
                out.u32(*gold as u32);
            }
            out.u32(self.offers.len() as u32);
            self.offers.iter().for_each(|offer| offer.encode(out));
            out.u8(self.packs.len() as u8);
            self.packs.iter().for_each(|player| player.encode(out));
        }
    }

    pub fn decode(input: &mut Reader) -> Result<Goods, DecodeError> {
        let gold = input.u32()?;
        let has_more =
            gold & HAS_MORE != 0 && input.since(crate::since::snapshot::M5_SPACE_VEHICLES_SHIPS);
        let gold = match has_more {
            true => (gold & !HAS_MORE) as i32,
            false => gold as i32,
        };
        let mut items: Vec<(u32, Item)> = Vec::new();
        for _ in 0..input.u32()? {
            let at = input.at();
            let id = input.u32()?;
            if items.last().is_some_and(|(last, _)| *last >= id) {
                return Err(input.invalid("goods item order", at));
            }
            items.push((id, Item::decode(input)?));
        }
        let mut trades: Vec<(u32, Trade)> = Vec::new();
        for _ in 0..input.u32()? {
            let at = input.at();
            let player = input.u32()?;
            if trades.last().is_some_and(|(last, _)| *last >= player) {
                return Err(input.invalid("goods trade order", at));
            }
            trades.push((player, Trade::decode(input)?));
        }
        let mut floor: Vec<(u32, Lying)> = Vec::new();
        for _ in 0..input.u32()? {
            let at = input.at();
            let id = input.u32()?;
            if floor.last().is_some_and(|(last, _)| *last >= id) {
                return Err(input.invalid("goods floor order", at));
            }
            floor.push((id, Lying::decode(input)?));
        }
        let mut costs: Vec<(u16, f32)> = Vec::new();
        if input.since(crate::since::snapshot::CLAUDE_K1_ROUTINES) {
            for _ in 0..input.u32()? {
                let at = input.at();
                let row = input.u16()?;
                if costs.last().is_some_and(|(last, _)| *last >= row) {
                    return Err(input.invalid("goods cost order", at));
                }
                costs.push((row, input.f32()?));
            }
        }
        let mut known = BTreeMap::new();
        if input.since(crate::since::snapshot::BR9_KNOWN) {
            for _ in 0..input.u32()? {
                let at = input.at();
                let facts = crate::pack::decode_item(input)?;
                if known
                    .last_key_value()
                    .is_some_and(|(last, _)| *last >= facts.template)
                {
                    return Err(input.invalid("goods known order", at));
                }
                known.insert(facts.template.clone(), facts);
            }
        }
        let mut empty: Vec<u32> = Vec::new();
        if input.since(crate::since::snapshot::EMPTY_CONTAINERS) {
            for _ in 0..input.u32()? {
                let at = input.at();
                let id = input.u32()?;
                if empty.last().is_some_and(|last| *last >= id) {
                    return Err(input.invalid("goods empty order", at));
                }
                empty.push(id);
            }
        }
        let mut seen_templates = BTreeSet::new();
        if input.since(crate::since::snapshot::PERAGUS_TELOS_2026_12_04) {
            for _ in 0..input.u32()? {
                seen_templates.insert(input.string()?);
            }
        }
        let (mut purses, mut offers, mut packs) = (Vec::new(), Vec::new(), Vec::new());
        if has_more {
            for _ in 0..input.u8()? {
                purses.push((input.u8()?, input.u32()? as i32));
            }
            for _ in 0..input.u32()? {
                offers.push(crate::script::quotes::Offer::decode(input)?);
            }
            for _ in 0..input.u8()? {
                packs.push(crate::script::mods::Purse::decode(input)?);
            }
        }
        Ok(Goods {
            gold,
            purses,
            packs,
            offers,
            items,
            trades,
            floor,
            costs,
            known,
            empty,
            seen_templates,
        })
    }
}

/// `baseitems.2da`'s credits (both games' row 57): taken, a stack of them
/// is that much gold.
pub const CREDITS: u16 = 57;

/// The first item's object id: items have their own range, apart from the
/// world's entities (`SimId`s) and the module and area.
pub const FIRST_ITEM: u32 = 0x7c00_0000;
/// The party's inventory as a holder: one for the whole party, the
/// leader's in scripts' eyes (`GetItemPossessor`).
pub const PARTY: u32 = 0x7e00_0003;

/// Whether `name` (case aside) names an item of `template`: the template,
/// or the resref of a module's own (`own_template`), as a route or a
/// script's resref names it.
pub fn names(template: &str, name: &str) -> bool {
    template.eq_ignore_ascii_case(name) || resref_of(template).eq_ignore_ascii_case(name)
}

/// An item in play: its template, who holds it (an object id, or
/// `PARTY`), the slot it is equipped in, its stack and charges, what
/// scripts set on it, and whether it never runs out (a store's).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub template: String,
    pub holder: u32,
    pub slot: Option<u8>,
    pub stack: u16,
    pub charges: u8,
    pub droppable: bool,
    pub plot: bool,
    pub identified: bool,
    pub infinite: bool,
    /// A script's `SetItemNonEquippable`: a player may not put it on.
    pub non_equippable: bool,
    /// The upgrades fitted to it (`upgrade.2da` rows as bits; KOTOR's
    /// `Upgrades`).
    pub upgrades: u32,
    /// TSL's: the upgrade item in each of its slots (`ItemFacts::
    /// slot_kinds`), by template; empty for none.
    pub fitted: Vec<String>,
}

impl Item {
    /// Whether `name` names it (`names`).
    pub fn is(&self, name: &str) -> bool {
        names(&self.template, name)
    }

    /// How many uses it has left (`ItemFacts::uses_left`).
    pub fn uses(&self, facts: &ItemFacts) -> u16 {
        facts.uses_left(self.stack, self.charges)
    }

    pub(crate) fn encode(&self, out: &mut Writer) {
        out.string(&self.template);
        out.u32(self.holder);
        out.u8(self.slot.unwrap_or(u8::MAX));
        out.u16(self.stack);
        out.u8(self.charges);
        out.u8(u8::from(self.droppable)
            | u8::from(self.plot) << 1
            | u8::from(self.identified) << 2
            | u8::from(self.infinite) << 3
            | u8::from(self.non_equippable) << 4);
        out.u32(self.upgrades);
        out.u32(self.fitted.len() as u32);
        for template in &self.fitted {
            out.string(template);
        }
    }

    pub(crate) fn decode(input: &mut Reader) -> Result<Item, DecodeError> {
        let template = input.string()?;
        let holder = input.u32()?;
        let slot = Some(input.u8()?).filter(|slot| *slot != u8::MAX);
        let stack = input.u16()?;
        let charges = input.u8()?;
        let flags = input.u8()?;
        Ok(Item {
            template,
            holder,
            slot,
            stack,
            charges,
            droppable: flags & 1 != 0,
            plot: flags & 2 != 0,
            identified: flags & 4 != 0,
            infinite: flags & 8 != 0,
            non_equippable: flags & 16 != 0,
            upgrades: input.u32()?,
            fitted: (0..input.u32()?)
                .map(|_| input.string())
                .collect::<Result<_, _>>()?,
        })
    }
}

/// The items in play by id, and which each holder has: read as the map
/// (`Deref`), changed only through `insert`, `remove` and `get_mut`, which
/// keep the holders' index, so what a holder has is found without looking
/// at every item (the items of every module left stay in play, thousands
/// by the late game). A copy has the same maps until one of the two changes, because every cell
/// of a universe has a copy.
#[derive(Clone, Default)]
pub struct Items {
    by_id: Shared<BTreeMap<u32, Item>>,
    by_holder: Shared<BTreeMap<u32, BTreeSet<u32>>>,
    /// A number no other items of this process have unless they hold the
    /// same (`stamp`). It is 0 without a change, because there are no items
    /// then. It is no part of the game's state: it is not written, hashed or
    /// compared.
    stamp: u64,
}

/// The next stamp: each is given once in a process.
fn next_stamp() -> u64 {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

impl Items {
    /// A number that changes whenever an item may have changed, been added
    /// or removed. Two reads of the same number are of the same items, so
    /// what was worked out from them still holds.
    pub fn stamp(&self) -> u64 {
        self.stamp
    }

    /// Something beside the items that is read with them has changed
    /// (`State::known`): the stamp changes too.
    pub(crate) fn touch(&mut self) {
        self.stamp = next_stamp();
    }

    pub fn insert(&mut self, id: u32, item: Item) -> Option<Item> {
        self.touch();
        let holder = item.holder;
        let was = self.by_id.insert(id, item);
        let by_holder = &mut *self.by_holder;
        if let Some(was) = &was {
            unindex(by_holder, id, was.holder);
        }
        by_holder.entry(holder).or_default().insert(id);
        was
    }

    pub fn remove(&mut self, id: &u32) -> Option<Item> {
        self.touch();
        if !self.by_id.contains_key(id) {
            return None;
        }
        let item = self.by_id.remove(id)?;
        unindex(&mut self.by_holder, *id, item.holder);
        Some(item)
    }

    /// The item to change; its holder's index follows it when done.
    pub fn get_mut(&mut self, id: &u32) -> Option<ItemMut<'_>> {
        self.touch();
        if !self.by_id.contains_key(id) {
            return None;
        }
        let item = self.by_id.get_mut(id)?;
        Some(ItemMut {
            id: *id,
            was: item.holder,
            item,
            by_holder: &mut self.by_holder,
        })
    }

    /// The ids of what `holder` has, to change one by one.
    pub fn ids_held_by(&self, holder: u32) -> Vec<u32> {
        self.held_by(holder).map(|(id, _)| id).collect()
    }

    /// The ids of what `holder` has, in order, without reading the items.
    pub fn held_ids(&self, holder: u32) -> impl Iterator<Item = u32> + '_ {
        self.by_holder.get(&holder).into_iter().flatten().copied()
    }

    /// What `holder` has, by id.
    pub fn held_by(&self, holder: u32) -> impl Iterator<Item = (u32, &Item)> {
        self.by_holder
            .get(&holder)
            .into_iter()
            .flatten()
            .map(|id| (*id, &self.by_id[id]))
    }
}

fn unindex(by_holder: &mut BTreeMap<u32, BTreeSet<u32>>, id: u32, holder: u32) {
    if let Some(held) = by_holder.get_mut(&holder) {
        held.remove(&id);
        if held.is_empty() {
            by_holder.remove(&holder);
        }
    }
}

impl std::ops::Deref for Items {
    type Target = BTreeMap<u32, Item>;

    fn deref(&self) -> &BTreeMap<u32, Item> {
        &self.by_id
    }
}

impl PartialEq for Items {
    fn eq(&self, other: &Items) -> bool {
        self.by_id == other.by_id
    }
}

impl std::fmt::Debug for Items {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.by_id.fmt(f)
    }
}

impl<'a> IntoIterator for &'a Items {
    type Item = (&'a u32, &'a Item);
    type IntoIter = std::collections::btree_map::Iter<'a, u32, Item>;

    fn into_iter(self) -> Self::IntoIter {
        self.by_id.iter()
    }
}

/// An item being changed (`Items::get_mut`): moved to another holder, it
/// is indexed under it once let go.
pub struct ItemMut<'a> {
    id: u32,
    was: u32,
    item: &'a mut Item,
    by_holder: &'a mut Shared<BTreeMap<u32, BTreeSet<u32>>>,
}

impl std::ops::Deref for ItemMut<'_> {
    type Target = Item;

    fn deref(&self) -> &Item {
        self.item
    }
}

impl std::ops::DerefMut for ItemMut<'_> {
    fn deref_mut(&mut self) -> &mut Item {
        self.item
    }
}

impl Drop for ItemMut<'_> {
    fn drop(&mut self) {
        let now = self.item.holder;
        if self.was != now {
            let by_holder = &mut **self.by_holder;
            unindex(by_holder, self.id, self.was);
            by_holder.entry(now).or_default().insert(self.id);
        }
    }
}

/// What a sheet's equipment adds: a weapon in each hand, the body's armour,
/// the guards of everything worn (on a sheet read without its items).
pub fn dress<'a>(sheet: Sheet, worn: impl IntoIterator<Item = (u8, &'a ItemFacts)>) -> Sheet {
    rewear(sheet, &[], &worn.into_iter().collect::<Vec<_>>())
}

/// Whether `left` may be held in the off hand with `right` in the main
/// hand (KOTOR's pairing; the equip screen offers only these): both
/// one-handed, not double-bladed, and both melee or both ranged. No saber
/// beside a pistol, nothing beside a two-handed weapon.
pub fn pairs(right: &Weapon, left: &Weapon) -> bool {
    pairs_with_rules(right, left, &rules::DEFAULTS)
}

/// Like [`pairs`], reading `rules.weapons.pistol.allow_saber_blaster` from
/// `book` to optionally permit a one-handed melee/saber weapon in the right
/// hand beside a one-handed blaster pistol in the left hand.
pub fn pairs_with_rules(right: &Weapon, left: &Weapon, book: &rules::RuleBook) -> bool {
    pairs_with(right, left, book.weapons.pistol.allow_saber_blaster)
}

/// Like [`pairs`], also permitting a one-handed melee/saber weapon in the
/// right hand beside a one-handed blaster pistol in the left hand when
/// `allow_saber_blaster` is true (`rules.weapons.pistol.allow_saber_blaster`).
pub fn pairs_with(right: &Weapon, left: &Weapon, allow_saber_blaster: bool) -> bool {
    use crate::combat::sheet::{Delivery, build};
    let single = |weapon: &Weapon| {
        weapon.build & build::ONE_HANDED != 0 && weapon.build & build::DOUBLE == 0
    };
    if !single(right) || !single(left) {
        return false;
    }
    if right.delivery.ranged() == left.delivery.ranged() {
        return true;
    }
    allow_saber_blaster
        && matches!(right.delivery, Delivery::Saber(_) | Delivery::Melee)
        && matches!(left.delivery, Delivery::Blaster(_))
}

/// `sheet` as wearing `after` instead of `before`: once either hand's item
/// changed, both hands take their items' weapons (none for an empty one; a
/// sheet no hand item ever touched keeps its own, a dev sheet's), the body's armour its defence and
/// DEX cap, and the guards, what they give the wearer (`Sheet::gear`) and
/// whether a stealth unit is worn (`flags::STEALTH_UNIT`) are those of
/// everything worn after (`slots::worn`: not the second weapon set).
pub fn rewear(mut sheet: Sheet, before: &[(u8, &ItemFacts)], after: &[(u8, &ItemFacts)]) -> Sheet {
    // Both executables build the Force item mask from every slot, the
    // second weapon set's too.
    let force_items = after
        .iter()
        .fold(0, |bits, (_, facts)| bits | facts.force_item);
    let after: Vec<(u8, &ItemFacts)> = after
        .iter()
        .copied()
        .filter(|(slot, _)| slots::worn(*slot))
        .collect();
    let after = after.as_slice();
    let changed = |slot: u8| in_slot(before, slot) != in_slot(after, slot);
    let hands = [slots::RIGHT_WEAPON, slots::LEFT_WEAPON];
    if hands.into_iter().any(changed) {
        for (hand, slot) in hands.into_iter().enumerate() {
            sheet.weapons[hand] = in_slot(after, slot).and_then(|facts| facts.weapon);
        }
    }
    if changed(slots::BODY) {
        let armour = |worn| in_slot(worn, slots::BODY).and_then(|facts| facts.armour);
        let (was, now) = (
            armour(before).unwrap_or(Armour::NONE),
            armour(after).unwrap_or(Armour::NONE),
        );
        sheet.defence = sheet
            .defence
            .saturating_sub(was.defence)
            .saturating_add(now.defence);
        sheet.dex_cap = now.dex_cap;
    }
    let mut guards = Guards::default();
    for (_, facts) in after {
        add_guards(&mut guards, &facts.guards);
    }
    sheet.guards = guards;
    sheet.gear = after
        .iter()
        .fold(Gear::default(), |gear, (_, facts)| gear.with(&facts.gear));
    sheet.gear.force_items = force_items;
    if after.iter().any(|(_, facts)| facts.launcher) {
        sheet.gear.traits |= crate::combat::gear::traits::WRIST_LAUNCHER;
    }
    let unit = crate::combat::sheet::flags::STEALTH_UNIT;
    if after.iter().any(|(_, facts)| facts.stealth_unit) {
        sheet.flags |= unit;
    } else {
        sheet.flags &= !unit;
    }
    sheet
}

/// The item worn in `slot`, if any.
fn in_slot<'a>(worn: &[(u8, &'a ItemFacts)], slot: u8) -> Option<&'a ItemFacts> {
    worn.iter()
        .find(|(at, _)| *at == slot)
        .map(|(_, facts)| *facts)
}

/// Guards adding up: immunity and vulnerability within ±100, the best
/// resistance.
fn add_guards(guards: &mut Guards, more: &Guards) {
    for row in 0..DAMAGE_TYPES {
        let immunity = i16::from(guards.immunity[row]) + i16::from(more.immunity[row]);
        guards.immunity[row] = immunity.clamp(-100, 100) as i8;
        guards.resist[row] = guards.resist[row].max(more.resist[row]);
    }
}

/// What `held` (items and their uses left) gives a sheet of race `race` to
/// use in a fight, counted by their uses, every kind. An item is taken when
/// its Cast Spell property casts a row that an item button takes
/// (`ItemFacts::combat_row`), the item is for its race (`ItemFacts::fits`),
/// and `rows` says the row has an impact script (the games' `spells.2da`
/// `impactscript`, which does what the item does). A row the engine does
/// not name is taken only when its item uses it on its own user as well:
/// a droid's worn stun ray is used on a foe, not by a button.
pub fn kinds<'a>(
    race: u8,
    held: impl IntoIterator<Item = (u16, &'a ItemFacts)>,
    rows: impl Fn(u16) -> RowUse,
) -> Vec<Carried> {
    let mut kinds: Vec<Carried> = Vec::new();
    for (uses, facts) in held {
        let taken = |row: &u16| {
            let data = rows(*row);
            data.scripted && (items::use_of(*row).is_some() || data.on_user)
        };
        let Some(row) = facts
            .combat_row()
            .filter(|row| uses > 0 && facts.fits(race) && taken(row))
        else {
            continue;
        };
        let count = uses.min(255) as u8;
        match kinds.iter_mut().find(|kind| kind.row == row) {
            Some(kind) => kind.count = kind.count.saturating_add(count),
            None => kinds.push(Carried { row, count }),
        }
    }
    kinds
}

/// The `spells.2da` row an item casts when it is a device. A device is an
/// item that a character carries and uses on itself, whose row no item key
/// takes (`items::use_of`), such as K1's Sonic Emitter on the Manaan sea
/// floor. The item must not be one that is worn in a slot to be used, it
/// must be for race `race`, and `rows` must say that the row has an impact
/// script and is used on the item's own user. The player can put a device
/// on the action bar (`combat::bar::Content::Device`). The power wheel lists
/// every device the party carries that is not on the bar
/// (`combat::bar::wheel`).
pub fn device_row(facts: &ItemFacts, race: u8, rows: impl Fn(u16) -> RowUse) -> Option<u16> {
    let row = facts.spell?.row;
    let data = rows(row);
    let device = facts.slots == 0
        && items::use_of(row).is_none()
        && facts.fits(race)
        && data.scripted
        && data.on_user;
    device.then_some(row)
}

/// A device the party carries (`device_row`): the `spells.2da` row it
/// casts, and the first item of the party's goods that casts it, by its id
/// and its template.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Device {
    pub row: u16,
    pub item: u32,
    pub template: String,
}

/// The devices the party carries in `goods` that `who`, a character of race
/// `race`, may use, one for each `spells.2da` row, the lowest row first. An item
/// with no uses left is not taken, as the sim does not take it
/// (`world::item_uses`). `catalog` is the module's.
pub fn devices(
    (goods, who): (&Goods, crate::SimId),
    catalog: &Catalog,
    race: u8,
    rows: impl Fn(u16) -> RowUse,
) -> Vec<Device> {
    let mut devices: Vec<Device> = Vec::new();
    for (item, held) in goods.carried(goods.pack_of(who.0)) {
        let Some(facts) = goods.facts(catalog, &held.template) else {
            continue;
        };
        if held.uses(facts) == 0 {
            continue;
        }
        let Some(row) = device_row(facts, race, &rows) else {
            continue;
        };
        if devices.iter().all(|known| known.row != row) {
            devices.push(Device {
                row,
                item,
                template: held.template.clone(),
            });
        }
    }
    devices.sort_by_key(|device| device.row);
    devices
}

/// The `kinds` that fit a sheet's `items::KINDS` slots: the first, or those a
/// party member's `picks` keep where it carries more (`Picks::slotted`).
pub fn usable<'a>(
    race: u8,
    held: impl IntoIterator<Item = (u16, &'a ItemFacts)>,
    rows: impl Fn(u16) -> RowUse,
    picks: Option<&crate::combat::picks::Picks>,
) -> [Option<Carried>; items::KINDS] {
    let kinds = kinds(race, held, rows);
    let kept = match picks {
        Some(picks) if kinds.len() > items::KINDS => {
            picks.slotted(&kinds, race == crate::combat::sheet::races::DROID)
        }
        _ => kinds,
    };
    std::array::from_fn(|at| kept.get(at).copied())
}
