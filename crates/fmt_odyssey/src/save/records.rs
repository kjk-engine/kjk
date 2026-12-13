//! The GFF files of a save, read into typed records.
//!
//! A field the record reads but the file leaves out reads as the games
//! read a missing field: 0, false or empty. Each record keeps the GFF
//! struct it was read from (`raw`), so a reader that needs a field this
//! module does not name still finds it there.

use crate::FormatError;
use crate::gff::{Gff, GffStruct, GffValue, LocString};
use crate::save::{MAX_SCREEN_BYTES, Part, Problem, SaveError};
use crate::text::code_page;
use crate::texture::Texture;

/// Local variables of an object, a module or an area: a GFF struct's
/// `SWVarTable`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Locals {
    /// `BitArray`, a list of 32-bit words. Boolean `i` is bit `i % 32` of
    /// word `i / 32`, counted from the lowest bit. kjk's own
    /// `local_boolean_read` numbers them the same way.
    pub boolean_words: Vec<u32>,
    /// `ByteArray`, one number in each byte.
    pub numbers: Vec<u8>,
}

impl Locals {
    /// The locals of the struct that has `SWVarTable` as a field. A
    /// struct without one has none set.
    pub fn read(owner: &GffStruct) -> Locals {
        let Some(table) = owner.child("SWVarTable") else {
            return Locals::default();
        };
        Locals {
            boolean_words: table
                .list("BitArray")
                .iter()
                .map(|word| word.uint("Variable").unwrap_or(0))
                .collect(),
            // The field is a BYTE in every real save. A wider one keeps its
            // lowest byte.
            numbers: table
                .list("ByteArray")
                .iter()
                .map(|number| number.uint("Variable").unwrap_or(0) as u8)
                .collect(),
        }
    }

    /// Whether boolean `index` is set. A boolean past the stored words is
    /// not set.
    pub fn boolean(&self, index: usize) -> bool {
        self.boolean_words
            .get(index / 32)
            .is_some_and(|word| word & (1 << (index % 32)) != 0)
    }

    /// Number `index`, or 0 past the stored numbers.
    pub fn number(&self, index: usize) -> u8 {
        self.numbers.get(index).copied().unwrap_or(0)
    }

    /// The indices of every boolean that is set, lowest first.
    pub fn set_booleans(&self) -> Vec<usize> {
        (0..self.boolean_words.len() * 32)
            .filter(|&index| self.boolean(index))
            .collect()
    }

    /// Whether no boolean and no number is set.
    pub fn is_empty(&self) -> bool {
        self.boolean_words.iter().all(|&word| word == 0) && self.numbers.iter().all(|&n| n == 0)
    }
}

/// One item: in the party's inventory, a creature's inventory or hands, a
/// container, a store, or on the ground. A saved item has no template
/// name. Its tag is usually the name of its template.
#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    /// `Tag`, as stored.
    pub tag: String,
    /// `BaseItem`, a row of `baseitems.2da`.
    pub base_item: i64,
    /// `LocalizedName`.
    pub name: Option<LocString>,
    /// `StackSize`.
    pub stack_size: i64,
    /// `Charges`.
    pub charges: i64,
    /// `Plot`.
    pub plot: bool,
    /// `Dropable`, spelled so in the files.
    pub droppable: bool,
    /// `Identified`.
    pub identified: bool,
    /// `NonEquippable`.
    pub non_equippable: bool,
    /// `Upgrades`: in K1, one bit for each upgrade fitted.
    pub upgrades: u32,
    /// `UpgradeSlot0` to `UpgradeSlot5`: in KOTOR 2, a row of
    /// `upgrade.2da` for each upgrade slot, or -1 for an empty slot. `None`
    /// for an item without `UpgradeSlot0`, as every K1 item is. A later slot
    /// the item leaves out reads as -1.
    pub upgrade_slots: Option<[i64; 6]>,
    pub raw: GffStruct,
}

const UPGRADE_SLOTS: [&str; 6] = [
    "UpgradeSlot0",
    "UpgradeSlot1",
    "UpgradeSlot2",
    "UpgradeSlot3",
    "UpgradeSlot4",
    "UpgradeSlot5",
];

impl Item {
    pub fn read(node: &GffStruct) -> Item {
        Item {
            tag: text(node, "Tag"),
            base_item: int(node, "BaseItem"),
            name: node.locstring("LocalizedName").cloned(),
            stack_size: int(node, "StackSize"),
            charges: int(node, "Charges"),
            plot: flag(node, "Plot"),
            droppable: flag(node, "Dropable"),
            identified: flag(node, "Identified"),
            non_equippable: flag(node, "NonEquippable"),
            upgrades: node.uint("Upgrades").unwrap_or(0),
            upgrade_slots: node
                .get(UPGRADE_SLOTS[0])
                .is_some()
                .then(|| UPGRADE_SLOTS.map(|slot| node.int(slot).unwrap_or(-1))),
            raw: node.clone(),
        }
    }

    fn list(owner: &GffStruct, label: &str) -> Vec<Item> {
        owner.list(label).iter().map(Item::read).collect()
    }
}

/// An item a creature has equipped.
#[derive(Debug, Clone, PartialEq)]
pub struct Equipped {
    /// The slot, as its bit: the item's GFF struct id in `Equip_ItemList`.
    /// 2 is body armour, 16 is the right hand, and 262144 is KOTOR 2's
    /// second right-hand weapon.
    pub slot: u32,
    pub item: Item,
}

/// Hit points or Force points as a creature stores them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Points {
    /// `HitPoints` or `ForcePoints`: the base the current value is counted
    /// from.
    pub base: i64,
    /// `CurrentHitPoints` or `CurrentForce`.
    pub current: i64,
    /// `MaxHitPoints` or `MaxForcePoints`.
    pub max: i64,
}

/// A creature: a companion's `availnpcN.utc`, a puppet's `availpupN.utc`,
/// `pc.utc`, a player in a `Mod_PlayerList`, or a creature in an area.
#[derive(Debug, Clone, PartialEq)]
pub struct Creature {
    /// `Tag`, as stored.
    pub tag: String,
    /// `FirstName`.
    pub first_name: Option<LocString>,
    /// `LastName`.
    pub last_name: Option<LocString>,
    /// `SubraceIndex`: 1 is a Wookiee and 2 is a beast.
    pub subrace: i64,
    /// `HitPoints`, `CurrentHitPoints` and `MaxHitPoints`.
    pub hit_points: Points,
    /// `ForcePoints`, `CurrentForce` and `MaxForcePoints`.
    pub force_points: Points,
    /// `BonusForcePoints`, which only KOTOR 2 writes.
    pub bonus_force_points: Option<i64>,
    /// `XPosition`, `YPosition` and `ZPosition`.
    pub position: [f32; 3],
    /// `XOrientation`, `YOrientation` and `ZOrientation`.
    pub orientation: [f32; 3],
    /// `SWVarTable`.
    pub locals: Locals,
    /// `Equip_ItemList`.
    pub equipped: Vec<Equipped>,
    /// `ItemList`.
    pub items: Vec<Item>,
    pub raw: GffStruct,
}

impl Creature {
    pub fn read(node: &GffStruct) -> Creature {
        let points = |base, current, max| Points {
            base: int(node, base),
            current: int(node, current),
            max: int(node, max),
        };
        Creature {
            tag: text(node, "Tag"),
            first_name: node.locstring("FirstName").cloned(),
            last_name: node.locstring("LastName").cloned(),
            subrace: int(node, "SubraceIndex"),
            hit_points: points("HitPoints", "CurrentHitPoints", "MaxHitPoints"),
            force_points: points("ForcePoints", "CurrentForce", "MaxForcePoints"),
            bonus_force_points: node.int("BonusForcePoints"),
            position: floats(node, ["XPosition", "YPosition", "ZPosition"]),
            orientation: floats(node, ["XOrientation", "YOrientation", "ZOrientation"]),
            locals: Locals::read(node),
            equipped: node
                .list("Equip_ItemList")
                .iter()
                .map(|item| Equipped {
                    slot: item.id,
                    item: Item::read(item),
                })
                .collect(),
            items: Item::list(node, "ItemList"),
            raw: node.clone(),
        }
    }

    /// The creature's hit points now. They are stored relative to a base:
    /// `MaxHitPoints + CurrentHitPoints - HitPoints`. A Wookiee or a beast
    /// (`SubraceIndex` 1 or 2) has `HitPoints + CurrentHitPoints`, as
    /// KotOR.js reads them (`CreatureStatsService.getHP`). The K1 player at
    /// full health stores 0, 0 and 13, which is 13 hit points.
    pub fn current_hp(&self) -> i64 {
        let points = self.hit_points;
        match self.subrace {
            1 | 2 => points.base.saturating_add(points.current),
            _ => relative(points),
        }
    }

    /// The creature's Force points now, counted from their base as hit
    /// points are: `MaxForcePoints + CurrentForce - ForcePoints`. A
    /// creature with `MaxForcePoints` 0 has 0 Force points, whatever its
    /// other fields say. KOTOR 2's Bao-Dur stores `CurrentForce` 428 with
    /// `MaxForcePoints` 0.
    pub fn current_fp(&self) -> i64 {
        let points = self.force_points;
        if points.max == 0 { 0 } else { relative(points) }
    }
}

fn relative(points: Points) -> i64 {
    points
        .max
        .saturating_add(points.current)
        .saturating_sub(points.base)
}

/// A player in a `Mod_PlayerList`.
#[derive(Debug, Clone, PartialEq)]
pub struct Player {
    /// `Mod_IsPrimaryPlr`.
    pub primary: bool,
    pub creature: Creature,
}

/// A module's `Module.ifo` in a save, or an autosave's `pifo.ifo`.
#[derive(Debug, Clone, PartialEq)]
pub struct ModuleInfo {
    /// `Mod_PlayerList`: whoever was the player when the party left the
    /// module. The current module's list has the current player.
    pub players: Vec<Player>,
    /// The module's own locals, `SWVarTable`.
    pub locals: Locals,
    /// How many delayed script commands `EventQueue` has.
    pub events: usize,
    pub raw: Gff,
}

impl ModuleInfo {
    pub(crate) fn read(_file: &str, gff: Gff) -> Part<ModuleInfo> {
        let root = &gff.root;
        Ok(ModuleInfo {
            players: root
                .list("Mod_PlayerList")
                .iter()
                .map(|node| Player {
                    primary: flag(node, "Mod_IsPrimaryPlr"),
                    creature: Creature::read(node),
                })
                .collect(),
            locals: Locals::read(root),
            events: root.list("EventQueue").len(),
            raw: gff,
        })
    }
}

/// An object in an area that is not a creature: a door, a placeable, a
/// trigger, an encounter or a store. A saved object has no template name.
#[derive(Debug, Clone, PartialEq)]
pub struct AreaObject {
    /// `Tag`, as stored.
    pub tag: String,
    /// `X`, `Y` and `Z` for a door or a placeable, and `XPosition`,
    /// `YPosition` and `ZPosition` for the others.
    pub position: [f32; 3],
    /// `CurrentHP`, which doors and placeables have. A door the player
    /// bashed open stays in the list with 0 or less.
    pub current_hp: Option<i64>,
    /// `SWVarTable`.
    pub locals: Locals,
    /// `ItemList`: a placeable's or a store's items.
    pub items: Vec<Item>,
    pub raw: GffStruct,
}

impl AreaObject {
    fn read(node: &GffStruct) -> AreaObject {
        let position = if node.get("X").is_some() {
            floats(node, ["X", "Y", "Z"])
        } else {
            floats(node, ["XPosition", "YPosition", "ZPosition"])
        };
        AreaObject {
            tag: text(node, "Tag"),
            position,
            current_hp: node.int("CurrentHP"),
            locals: Locals::read(node),
            items: Item::list(node, "ItemList"),
            raw: node.clone(),
        }
    }

    fn list(owner: &GffStruct, label: &str) -> Vec<AreaObject> {
        owner.list(label).iter().map(AreaObject::read).collect()
    }
}

/// An area's `AreaProperties`, which the `.git` keeps.
#[derive(Debug, Clone, PartialEq)]
pub struct AreaProperties {
    /// `Unescapable`.
    pub unescapable: bool,
    /// `DisableTransit`, which only KOTOR 2 writes.
    pub disable_transit: Option<bool>,
    pub raw: GffStruct,
}

/// An area's `.git` in a save: every object in the area as it is now.
#[derive(Debug, Clone, PartialEq)]
pub struct AreaState {
    /// The area's own locals, the root's `SWVarTable`.
    pub locals: Locals,
    /// `AreaProperties`.
    pub properties: Option<AreaProperties>,
    /// `Creature List`.
    pub creatures: Vec<Creature>,
    /// `Door List`.
    pub doors: Vec<AreaObject>,
    /// `Placeable List`.
    pub placeables: Vec<AreaObject>,
    /// `TriggerList`.
    pub triggers: Vec<AreaObject>,
    /// `Encounter List`.
    pub encounters: Vec<AreaObject>,
    /// `StoreList`.
    pub stores: Vec<AreaObject>,
    /// `List`: items lying on the ground.
    pub items: Vec<Item>,
    pub raw: Gff,
}

impl AreaState {
    pub(crate) fn read(_file: &str, gff: Gff) -> Part<AreaState> {
        let root = &gff.root;
        Ok(AreaState {
            locals: Locals::read(root),
            properties: root.child("AreaProperties").map(|node| AreaProperties {
                unescapable: flag(node, "Unescapable"),
                disable_transit: node.int("DisableTransit").map(|value| value != 0),
                raw: node.clone(),
            }),
            creatures: root
                .list("Creature List")
                .iter()
                .map(Creature::read)
                .collect(),
            doors: AreaObject::list(root, "Door List"),
            placeables: AreaObject::list(root, "Placeable List"),
            triggers: AreaObject::list(root, "TriggerList"),
            encounters: AreaObject::list(root, "Encounter List"),
            stores: AreaObject::list(root, "StoreList"),
            items: Item::list(root, "List"),
            raw: gff,
        })
    }
}

/// `inventory.res`'s `ItemList`: the party's shared inventory.
pub(crate) fn inventory(_file: &str, gff: Gff) -> Part<Vec<Item>> {
    Ok(Item::list(&gff.root, "ItemList"))
}

/// A faction in `repute.fac`.
#[derive(Debug, Clone, PartialEq)]
pub struct Faction {
    /// `FactionName`.
    pub name: String,
    /// `FactionParentID`.
    pub parent: u32,
    /// `FactionGlobal`.
    pub global: bool,
}

/// How faction `from` regards faction `to`, from 0 (hostile) to 100
/// (friendly).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Standing {
    /// `FactionID1`.
    pub from: u32,
    /// `FactionID2`.
    pub to: u32,
    /// `FactionRep`.
    pub value: i64,
}

/// `repute.fac`: how each faction regards each other faction.
#[derive(Debug, Clone, PartialEq)]
pub struct Reputation {
    /// `FactionList`, in the order of the factions' numbers.
    pub factions: Vec<Faction>,
    /// `RepList`. A pair the file does not list keeps the game's value.
    pub standings: Vec<Standing>,
}

impl Reputation {
    pub(crate) fn read(_file: &str, gff: Gff) -> Part<Reputation> {
        let root = &gff.root;
        Ok(Reputation {
            factions: root
                .list("FactionList")
                .iter()
                .map(|node| Faction {
                    name: text(node, "FactionName"),
                    parent: node.uint("FactionParentID").unwrap_or(u32::MAX),
                    global: flag(node, "FactionGlobal"),
                })
                .collect(),
            standings: root
                .list("RepList")
                .iter()
                .map(|node| Standing {
                    from: node.uint("FactionID1").unwrap_or(0),
                    to: node.uint("FactionID2").unwrap_or(0),
                    value: int(node, "FactionRep"),
                })
                .collect(),
        })
    }
}

/// `savenfo.res`, the save's information file.
#[derive(Debug, Clone, PartialEq)]
pub struct SaveInfo {
    /// `SAVEGAMENAME`, the name the player gave the save.
    pub save_name: String,
    /// `AREANAME`.
    pub area_name: String,
    /// `LASTMODULE`, lowercased: the module the save was made in.
    pub last_module: String,
    /// `TIMEPLAYED`, in seconds.
    pub time_played: i64,
    /// `CHEATUSED`.
    pub cheat_used: i64,
    /// `PCAUTOSAVE`: whether the game made the save on arriving in a module.
    pub autosave: bool,
    /// `SCREENSHOT`, the loading screen an autosave names in place of a
    /// screenshot.
    pub screenshot: Option<String>,
    /// `GAMEPLAYHINT`.
    pub gameplay_hint: i64,
    /// `STORYHINT`, which only K1 writes.
    pub story_hint: Option<i64>,
    /// `STORYHINT0` to `STORYHINT9`, which only KOTOR 2 writes. The list
    /// stops at the first one missing.
    pub story_hints: Vec<i64>,
    /// `PORTRAIT0` to `PORTRAIT2`, the party's portraits.
    pub portraits: [Option<String>; 3],
    /// `PCNAME`, which only KOTOR 2 writes.
    pub pc_name: Option<String>,
    /// `TIMESTAMP`, which only KOTOR 2 writes.
    pub timestamp: Option<i64>,
    /// `SAVENUMBER`, which only KOTOR 2 writes.
    pub save_number: Option<i64>,
    /// `AUTOSAVEPARAMS`, which autosaves have.
    pub autosave_params: Option<AutosaveParams>,
    pub raw: Gff,
}

/// An autosave's `AUTOSAVEPARAMS`: how to arrive in the module.
#[derive(Debug, Clone, PartialEq)]
pub struct AutosaveParams {
    /// `STARTWAYPOINT`, the waypoint to arrive at, or `None` when empty.
    pub start_waypoint: Option<String>,
    /// `LOADMUSIC`.
    pub load_music: Option<String>,
    /// `MOVIE1` to `MOVIE6`, the movies to play before arriving. Empty
    /// ones are left out.
    pub movies: Vec<String>,
    pub raw: GffStruct,
}

const STORY_HINTS: [&str; 10] = [
    "STORYHINT0",
    "STORYHINT1",
    "STORYHINT2",
    "STORYHINT3",
    "STORYHINT4",
    "STORYHINT5",
    "STORYHINT6",
    "STORYHINT7",
    "STORYHINT8",
    "STORYHINT9",
];

impl SaveInfo {
    pub(crate) fn read(_file: &str, gff: Gff) -> Part<SaveInfo> {
        let root = &gff.root;
        Ok(SaveInfo {
            save_name: text(root, "SAVEGAMENAME"),
            area_name: text(root, "AREANAME"),
            last_module: text(root, "LASTMODULE").to_ascii_lowercase(),
            time_played: int(root, "TIMEPLAYED"),
            cheat_used: int(root, "CHEATUSED"),
            autosave: flag(root, "PCAUTOSAVE"),
            screenshot: root.resref("SCREENSHOT"),
            gameplay_hint: int(root, "GAMEPLAYHINT"),
            story_hint: root.int("STORYHINT"),
            story_hints: STORY_HINTS
                .iter()
                .map_while(|label| root.int(label))
                .collect(),
            portraits: ["PORTRAIT0", "PORTRAIT1", "PORTRAIT2"].map(|label| root.resref(label)),
            pc_name: root.bytes("PCNAME").map(code_page),
            timestamp: root.int("TIMESTAMP"),
            save_number: root.int("SAVENUMBER"),
            autosave_params: root.child("AUTOSAVEPARAMS").map(|node| AutosaveParams {
                start_waypoint: node.resref("STARTWAYPOINT"),
                load_music: node.resref("LOADMUSIC"),
                movies: ["MOVIE1", "MOVIE2", "MOVIE3", "MOVIE4", "MOVIE5", "MOVIE6"]
                    .iter()
                    .filter_map(|label| node.resref(label))
                    .collect(),
                raw: node.clone(),
            }),
            raw: gff,
        })
    }
}

/// A global location: a position and an orientation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Location {
    pub position: [f32; 3],
    /// A direction the location faces.
    pub orientation: [f32; 3],
}

/// `GLOBALVARS.res`: every global variable's name and value, in the file's
/// order. The game writes every global its `globalcat.2da` declares, and a
/// mod that edits the table moves the positions, so a global is found by
/// its name.
#[derive(Debug, Clone, PartialEq)]
pub struct Globals {
    /// `CatBoolean` and `ValBoolean`. The values are packed eight to a
    /// byte, and the first name is the highest bit of the first byte.
    pub booleans: Vec<(String, bool)>,
    /// `CatNumber` and `ValNumber`, one signed byte each.
    pub numbers: Vec<(String, i8)>,
    /// `CatLocation` and `ValLocation`, 24 bytes each: three floats of
    /// position and three of orientation. `ValLocation` has room for 100.
    pub locations: Vec<(String, Location)>,
    /// `CatString` and `ValString`.
    pub strings: Vec<(String, String)>,
}

/// The bytes of one global location.
const LOCATION_BYTES: usize = 24;

impl Globals {
    pub(crate) fn read(file: &str, gff: Gff) -> Part<Globals> {
        let root = &gff.root;
        let names = |label: &str| -> Vec<String> {
            root.list(label)
                .iter()
                .map(|node| text(node, "Name"))
                .collect()
        };
        let booleans = names("CatBoolean");
        let bits = values(file, root, "ValBoolean", booleans.len().div_ceil(8))?;
        let numbers = names("CatNumber");
        let bytes = values(file, root, "ValNumber", numbers.len())?;
        let locations = names("CatLocation");
        let places = values(
            file,
            root,
            "ValLocation",
            locations.len().saturating_mul(LOCATION_BYTES),
        )?;
        let strings = names("CatString");
        let texts = root.list("ValString");
        if texts.len() < strings.len() {
            return Err(SaveError::field(
                file,
                "ValString",
                Problem::Short {
                    needed: strings.len() as u64,
                    found: texts.len() as u64,
                },
            ));
        }
        Ok(Globals {
            booleans: booleans
                .into_iter()
                .enumerate()
                .map(|(index, name)| (name, bits[index / 8] & (0x80 >> (index % 8)) != 0))
                .collect(),
            numbers: numbers
                .into_iter()
                .zip(bytes)
                .map(|(name, &byte)| (name, byte as i8))
                .collect(),
            locations: locations
                .into_iter()
                .zip(places.as_chunks::<LOCATION_BYTES>().0)
                .map(|(name, bytes)| {
                    let float = |at: usize| {
                        f32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
                    };
                    let location = Location {
                        position: [float(0), float(4), float(8)],
                        orientation: [float(12), float(16), float(20)],
                    };
                    (name, location)
                })
                .collect(),
            strings: strings
                .into_iter()
                .zip(texts)
                .map(|(name, node)| (name, text(node, "String")))
                .collect(),
        })
    }
}

/// The bytes of VOID field `label`, which must have at least `needed`.
/// A field that is missing reads as empty.
fn values<'a>(file: &str, node: &'a GffStruct, label: &str, needed: usize) -> Part<&'a [u8]> {
    let bytes = void(file, node, label)?.unwrap_or(&[]);
    if bytes.len() < needed {
        let problem = if node.get(label).is_none() {
            Problem::Missing
        } else {
            Problem::Short {
                needed: needed as u64,
                found: bytes.len() as u64,
            }
        };
        return Err(SaveError::field(file, label, problem));
    }
    Ok(bytes)
}

/// The bytes of VOID field `label`, or `None` when it is missing.
fn void<'a>(file: &str, node: &'a GffStruct, label: &str) -> Part<Option<&'a [u8]>> {
    match node.get(label) {
        None => Ok(None),
        Some(GffValue::Void(bytes)) => Ok(Some(bytes)),
        Some(_) => Err(SaveError::field(
            file,
            label,
            Problem::FieldType {
                expected: "a VOID field",
            },
        )),
    }
}

/// A member of the party in `PT_MEMBERS`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Member {
    /// `PT_MEMBER_ID`, the companion's number.
    pub id: i64,
    /// `PT_IS_LEADER`.
    pub leader: bool,
}

/// Whether a companion or a puppet can join the party.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Availability {
    /// `PT_NPC_AVAIL` or `PT_PUP_AVAIL`.
    pub available: bool,
    /// `PT_NPC_SELECT` or `PT_PUP_SELECT`.
    pub selectable: bool,
}

/// The galaxy map, `GlxyMap`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GalaxyMap {
    /// `GlxyMapNumPnts`.
    pub planets: i64,
    /// `GlxyMapPlntMsk`. Bits 0 to 15 mark the available planets, and bits
    /// 16 to 31 the selectable planets (KotOR.js, `Planetary.ts`).
    pub mask: u32,
    /// `GlxyMapSelPnt`, the selected planet, or -1 for none.
    pub selected: i64,
}

impl GalaxyMap {
    /// Whether planet `planet` (0 to 15) is available.
    pub fn available(&self, planet: u32) -> bool {
        planet < 16 && self.mask & (1 << planet) != 0
    }

    /// Whether planet `planet` (0 to 15) can be selected.
    pub fn selectable(&self, planet: u32) -> bool {
        planet < 16 && self.mask & (1 << (planet + 16)) != 0
    }
}

/// An entry of the journal, `JNL_Entries`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JournalEntry {
    /// `JNL_PlotID`, the quest's tag.
    pub plot_id: String,
    /// `JNL_State`.
    pub state: i64,
    /// `JNL_Date`.
    pub date: i64,
    /// `JNL_Time`.
    pub time: i64,
}

/// `PARTYTABLE.res`: the party, the gold, the galaxy map, the journal and
/// more.
#[derive(Debug, Clone, PartialEq)]
pub struct PartyTable {
    /// `PT_PCNAME`, which only KOTOR 2 writes.
    pub pc_name: Option<String>,
    /// `PT_GOLD`.
    pub gold: i64,
    /// `PT_ITEM_COMPONEN`, KOTOR 2's components. The label is cut short at
    /// 16 characters in the files.
    pub components: Option<i64>,
    /// `PT_ITEM_CHEMICAL`, KOTOR 2's chemicals.
    pub chemicals: Option<i64>,
    /// `PT_XP_POOL`.
    pub xp_pool: i64,
    /// `PT_PLAYEDSECONDS`.
    pub played_seconds: Option<i64>,
    /// `PT_CONTROLLED_NP`, the companion the player controls, or -1 for
    /// none. The label is cut short at 16 characters in the files.
    pub controlled_npc: i64,
    /// `PT_SOLOMODE`.
    pub solo_mode: bool,
    /// `PT_CHEAT_USED`.
    pub cheat_used: bool,
    /// `PT_MEMBERS`, checked against `PT_NUM_MEMBERS`.
    pub members: Vec<Member>,
    /// `PT_PUPPETS`'s `PT_PUPPET_ID`, checked against `PT_NUM_PUPPETS`.
    /// Only KOTOR 2 has puppets.
    pub puppets: Vec<i64>,
    /// `PT_AVAIL_NPCS`, one for each companion number.
    pub available_npcs: Vec<Availability>,
    /// `PT_AVAIL_PUPS`, one for each puppet number.
    pub available_puppets: Vec<Availability>,
    /// `PT_INFLUENCE`'s `PT_NPC_INFLUENCE`, one for each companion number.
    /// Only KOTOR 2 has it. -1 means none.
    pub influence: Option<Vec<i64>>,
    /// `PT_AISTATE`.
    pub ai_state: i64,
    /// `PT_FOLLOWSTATE`.
    pub follow_state: i64,
    /// `GlxyMap`.
    pub galaxy_map: Option<GalaxyMap>,
    /// `PT_PAZAAKCARDS`'s `PT_PAZAAKCOUNT`, how many of each card the
    /// player has.
    pub pazaak_cards: Vec<i64>,
    /// `PT_PAZSIDELIST`'s `PT_PAZSIDECARD`, the side deck.
    pub pazaak_side_deck: Vec<i64>,
    /// `PT_TUT_WND_SHOWN`: 6 bytes in K1 and 33 in KOTOR 2.
    pub tutorials: Vec<u8>,
    /// `PT_LAST_GUI_PNL`.
    pub last_gui_panel: i64,
    /// `PT_COST_MULT_LIS`'s `PT_COST_MULT_VAL`. The label is cut short at
    /// 16 characters in the files.
    pub cost_multipliers: Vec<f32>,
    /// `PT_DISABLEMAP`.
    pub disable_map: Option<bool>,
    /// `PT_DISABLEREGEN`, which only KOTOR 2 writes.
    pub disable_regen: Option<bool>,
    /// `JNL_Entries`.
    pub journal: Vec<JournalEntry>,
    pub raw: Gff,
}

/// The three party table labels the files cut short at 16 characters.
const COMPONENTS: &str = "PT_ITEM_COMPONEN";
const CONTROLLED: &str = "PT_CONTROLLED_NP";
const COST_MULTIPLIERS: &str = "PT_COST_MULT_LIS";

impl PartyTable {
    pub(crate) fn read(file: &str, gff: Gff) -> Part<PartyTable> {
        let root = &gff.root;
        let members: Vec<Member> = root
            .list("PT_MEMBERS")
            .iter()
            .map(|node| Member {
                id: int(node, "PT_MEMBER_ID"),
                leader: flag(node, "PT_IS_LEADER"),
            })
            .collect();
        counted(file, root, "PT_NUM_MEMBERS", members.len())?;
        let puppets: Vec<i64> = root
            .list("PT_PUPPETS")
            .iter()
            .map(|node| int(node, "PT_PUPPET_ID"))
            .collect();
        counted(file, root, "PT_NUM_PUPPETS", puppets.len())?;
        let availability = |label: &str, available: &str, selectable: &str| {
            root.list(label)
                .iter()
                .map(|node| Availability {
                    available: flag(node, available),
                    selectable: flag(node, selectable),
                })
                .collect()
        };
        let numbers = |label: &str, field: &str| -> Vec<i64> {
            root.list(label)
                .iter()
                .map(|node| int(node, field))
                .collect()
        };
        Ok(PartyTable {
            pc_name: root.bytes("PT_PCNAME").map(code_page),
            gold: int(root, "PT_GOLD"),
            components: root.int(COMPONENTS),
            chemicals: root.int("PT_ITEM_CHEMICAL"),
            xp_pool: int(root, "PT_XP_POOL"),
            played_seconds: root.int("PT_PLAYEDSECONDS"),
            controlled_npc: root.int(CONTROLLED).unwrap_or(-1),
            solo_mode: flag(root, "PT_SOLOMODE"),
            cheat_used: flag(root, "PT_CHEAT_USED"),
            members,
            puppets,
            available_npcs: availability("PT_AVAIL_NPCS", "PT_NPC_AVAIL", "PT_NPC_SELECT"),
            available_puppets: availability("PT_AVAIL_PUPS", "PT_PUP_AVAIL", "PT_PUP_SELECT"),
            influence: root
                .get("PT_INFLUENCE")
                .is_some()
                .then(|| numbers("PT_INFLUENCE", "PT_NPC_INFLUENCE")),
            ai_state: int(root, "PT_AISTATE"),
            follow_state: int(root, "PT_FOLLOWSTATE"),
            galaxy_map: root.child("GlxyMap").map(|node| GalaxyMap {
                planets: int(node, "GlxyMapNumPnts"),
                mask: node.uint("GlxyMapPlntMsk").unwrap_or(0),
                selected: node.int("GlxyMapSelPnt").unwrap_or(-1),
            }),
            pazaak_cards: numbers("PT_PAZAAKCARDS", "PT_PAZAAKCOUNT"),
            pazaak_side_deck: numbers("PT_PAZSIDELIST", "PT_PAZSIDECARD"),
            tutorials: void(file, root, "PT_TUT_WND_SHOWN")?
                .unwrap_or(&[])
                .to_vec(),
            last_gui_panel: int(root, "PT_LAST_GUI_PNL"),
            cost_multipliers: root
                .list(COST_MULTIPLIERS)
                .iter()
                .map(|node| node.float("PT_COST_MULT_VAL").unwrap_or(1.0))
                .collect(),
            disable_map: root.int("PT_DISABLEMAP").map(|value| value != 0),
            disable_regen: root.int("PT_DISABLEREGEN").map(|value| value != 0),
            journal: root
                .list("JNL_Entries")
                .iter()
                .map(|node| JournalEntry {
                    plot_id: text(node, "JNL_PlotID"),
                    state: int(node, "JNL_State"),
                    date: int(node, "JNL_Date"),
                    time: int(node, "JNL_Time"),
                })
                .collect(),
            raw: gff,
        })
    }
}

/// Fails when count field `label` is there and differs from `found`, the
/// length of the list it counts.
fn counted(file: &str, node: &GffStruct, label: &str, found: usize) -> Part<()> {
    match node.int(label) {
        Some(declared) if u64::try_from(declared).ok() != Some(found as u64) => {
            Err(SaveError::field(
                file,
                label,
                Problem::Count {
                    declared,
                    found: found as u64,
                },
            ))
        }
        _ => Ok(()),
    }
}

/// `Screen.tga`, the save's screenshot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Screenshot {
    pub width: usize,
    pub height: usize,
    /// Four bytes for each pixel, red, green, blue and alpha, with the top
    /// row first.
    pub rgba: Vec<u8>,
}

impl Screenshot {
    pub(crate) fn read(file: &str, bytes: &[u8]) -> Part<Screenshot> {
        let header = |at: usize| {
            bytes.get(at..at + 2).map_or(0, |pair| {
                usize::from(u16::from_le_bytes([pair[0], pair[1]]))
            })
        };
        // The header's width and height, checked before the picture is
        // decoded.
        let size = header(12) as u64 * header(14) as u64 * 4;
        if size > MAX_SCREEN_BYTES {
            return Err(SaveError::field(
                file,
                "size",
                Problem::TooLarge {
                    size,
                    limit: MAX_SCREEN_BYTES,
                },
            ));
        }
        let texture = Texture::parse_tga(bytes)
            .map_err(|error| SaveError::new(file, Problem::Format(error)))?;
        let rgba = texture.rgba(0, 0).ok_or_else(|| {
            SaveError::new(
                file,
                Problem::Format(FormatError::Unsupported {
                    format: "TGA",
                    what: "a picture with no image".into(),
                }),
            )
        })?;
        Ok(Screenshot {
            width: texture.width(),
            height: texture.height(),
            rgba,
        })
    }
}

fn int(node: &GffStruct, label: &str) -> i64 {
    node.int(label).unwrap_or(0)
}

fn flag(node: &GffStruct, label: &str) -> bool {
    int(node, label) != 0
}

/// A string field, one character for each byte of the game's code page
/// (`code_page`), or empty when it is missing.
fn text(node: &GffStruct, label: &str) -> String {
    node.bytes(label).map(code_page).unwrap_or_else(String::new)
}

fn floats(node: &GffStruct, labels: [&str; 3]) -> [f32; 3] {
    labels.map(|label| node.float(label).unwrap_or(0.0))
}
