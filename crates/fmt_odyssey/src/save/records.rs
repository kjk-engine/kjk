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
    /// `SubraceIndex`, a row of `subrace.2da`. 1 is a Wookiee, 2 is a
    /// beast, and in KOTOR 2, 3 is Bao-Dur. The hit point rule is the same
    /// for every subrace.
    pub subrace: i64,
    /// `HitPoints`, `CurrentHitPoints` and `MaxHitPoints`.
    pub hit_points: Points,
    /// `ForcePoints`, `CurrentForce` and `MaxForcePoints`.
    pub force_points: Points,
    /// `BonusForcePoints`, which only KOTOR 2 writes. Whether
    /// `MaxForcePoints` already counts it is not known.
    pub bonus_force_points: Option<i64>,
    /// `XPosition`, `YPosition` and `ZPosition`.
    pub position: [f32; 3],
    /// `XOrientation`, `YOrientation` and `ZOrientation`: the direction the
    /// creature faces, as a vector. It is not an angle.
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

    /// The creature's hit points now: `MaxHitPoints + CurrentHitPoints -
    /// HitPoints`. `CurrentHitPoints` is counted against the base
    /// `HitPoints`, so a creature at full health has the two equal. The rule
    /// is the same for every creature, Wookiees and beasts included. The K1
    /// player at the start of the game stores 0, 0 and 13, which is 13 hit
    /// points. A dead creature comes out at -11.
    pub fn current_hp(&self) -> i64 {
        relative(self.hit_points)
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
    /// `EventQueue`, the module's pending events, in the order of the
    /// queue.
    pub events: Vec<Event>,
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
            events: root.list("EventQueue").iter().map(Event::read).collect(),
            raw: gff,
        })
    }

    /// The first player in `Mod_PlayerList` with `Mod_IsPrimaryPlr` set.
    pub fn primary_player(&self) -> Option<&Creature> {
        self.players
            .iter()
            .find(|player| player.primary)
            .map(|player| &player.creature)
    }
}

/// A pending event in a module's `EventQueue`, such as a delayed script
/// command.
#[derive(Debug, Clone, PartialEq)]
pub struct Event {
    /// `Day`, the game's day when the event is due.
    pub day: u32,
    /// `Time`, the game's time of day when the event is due.
    pub time: u32,
    /// `ObjectId`, the object the event is for.
    pub object: u32,
    /// `CallerId`, the object that made the event.
    pub caller: u32,
    /// `EventId`, the kind of event. 1 is a delayed or assigned script
    /// command, and 5 applies an effect. Events of kind 11 have no
    /// `EventData`.
    pub kind: u32,
    pub raw: GffStruct,
}

impl Event {
    fn read(node: &GffStruct) -> Event {
        let number = |label| node.uint(label).unwrap_or(0);
        Event {
            day: number("Day"),
            time: number("Time"),
            object: number("ObjectId"),
            caller: number("CallerId"),
            kind: number("EventId"),
            raw: node.clone(),
        }
    }

    /// `EventData`, whose layout depends on the kind, or `None` for an
    /// event without it.
    pub fn data(&self) -> Option<&GffStruct> {
        self.raw.child("EventData")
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
    /// `AreaMap`, the explored part of the area's map. It is `None` when
    /// the `.git` has none, as for an area without a map. A map that does
    /// not decode fails alone, and the rest of the `.git` still reads.
    pub map: Option<Part<AreaMap>>,
    pub raw: Gff,
}

impl AreaState {
    pub(crate) fn read(file: &str, gff: Gff) -> Part<AreaState> {
        let root = &gff.root;
        Ok(AreaState {
            map: root.child("AreaMap").map(|node| AreaMap::read(file, node)),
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

/// The explored part of an area's map: a `.git`'s `AreaMap`.
///
/// The map is a grid of `(w + 1) × (h + 1)` cells with one bit each. Here
/// `w` is `AreaMapResX` and `h` is `AreaMapResY`. Cell `(x, y)` is bit
/// number `(w + 1) × y + x`. The bits are kept in 32-bit words, the lowest
/// bit of each word first, and there are `(w + 1) × (h + 1) / 32 + 1`
/// words. The game uses the saved bits only when the width, the height and
/// the number of words equal what it computes from the area's `.are`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AreaMap {
    /// `AreaMapResX`, the width `w`. The grid has `w + 1` columns.
    pub width: u32,
    /// `AreaMapResY`, the height `h`. The grid has `h + 1` rows.
    pub height: u32,
    /// `AreaMapData`, as 32-bit words.
    pub words: Vec<u32>,
}

impl AreaMap {
    /// The grid's columns, `w + 1`.
    pub fn columns(&self) -> u64 {
        u64::from(self.width) + 1
    }

    /// The grid's rows, `h + 1`.
    pub fn rows(&self) -> u64 {
        u64::from(self.height) + 1
    }

    /// Whether cell `(x, y)` is explored. A cell outside the grid is not.
    pub fn explored(&self, x: u64, y: u64) -> bool {
        if x >= self.columns() || y >= self.rows() {
            return false;
        }
        let bit = self.columns() * y + x;
        usize::try_from(bit / 32)
            .ok()
            .and_then(|word| self.words.get(word))
            .is_some_and(|word| word & (1 << (bit % 32)) != 0)
    }

    /// Reads the map, and checks that `AreaMapData` has exactly the words
    /// the grid needs and that `AreaMapDataSize` counts its bytes.
    fn read(file: &str, node: &GffStruct) -> Part<AreaMap> {
        let size = |label: &str| -> Part<u32> {
            let value = node
                .int(label)
                .ok_or_else(|| SaveError::field(file, label, Problem::Missing))?;
            u32::try_from(value).map_err(|_| {
                SaveError::field(
                    file,
                    label,
                    Problem::FieldType {
                        expected: "a size of 0 or more",
                    },
                )
            })
        };
        let width = size("AreaMapResX")?;
        let height = size("AreaMapResY")?;
        let data = void(file, node, "AreaMapData")?
            .ok_or_else(|| SaveError::field(file, "AreaMapData", Problem::Missing))?;
        let cells = (u64::from(width) + 1).saturating_mul(u64::from(height) + 1);
        let expected = (cells / 32 + 1) * 4;
        let found = data.len() as u64;
        if found != expected {
            return Err(SaveError::field(
                file,
                "AreaMapData",
                Problem::Length {
                    unit: "bytes",
                    expected,
                    found,
                    exact: true,
                },
            ));
        }
        if let Some(declared) = node.int("AreaMapDataSize")
            && u64::try_from(declared).ok() != Some(found)
        {
            return Err(SaveError::field(
                file,
                "AreaMapDataSize",
                Problem::Count { declared, found },
            ));
        }
        Ok(AreaMap {
            width,
            height,
            words: data
                .as_chunks::<4>()
                .0
                .iter()
                .map(|word| u32::from_le_bytes(*word))
                .collect(),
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
    /// `CHEATUSED`. K1 writes 0 or 1. KOTOR 2 after Aspyr's update of 2015
    /// writes 2 in many saves, and what 2 means is not known.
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
    /// `TIMESTAMP`, which only KOTOR 2 writes: when the save was made, as a
    /// Windows FILETIME. [`SaveInfo::saved_at`] turns it into Unix seconds.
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
    /// `STARTWAYPOINT`, the tag of the waypoint to arrive at, as stored, or
    /// `None` when empty. The K1 code does not use the value `*`.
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
                start_waypoint: Some(text(node, "STARTWAYPOINT"))
                    .filter(|waypoint| !waypoint.is_empty()),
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

    /// When the save was made, in seconds since 1 January 1970 in UTC, read
    /// from `TIMESTAMP`. It is `None` when the save records no time, as no
    /// K1 save does, and when the time recorded is not after 1970.
    pub fn saved_at(&self) -> Option<u64> {
        let seconds = self.timestamp? / FILETIME_STEPS_PER_SECOND - FILETIME_SECONDS_BEFORE_1970;
        u64::try_from(seconds).ok().filter(|&seconds| seconds > 0)
    }
}

/// A Windows FILETIME counts 100-nanosecond steps, so there are ten million
/// steps in a second.
const FILETIME_STEPS_PER_SECOND: i64 = 10_000_000;

/// A Windows FILETIME counts from 1 January 1601. These are the seconds from
/// that day to 1 January 1970, where Unix time starts.
const FILETIME_SECONDS_BEFORE_1970: i64 = 11_644_473_600;

/// A global location: a position and a facing. It has no area.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Location {
    /// x, y and z, in metres.
    pub position: [f32; 3],
    /// The facing as a direction vector: x, y and z. It is not an angle. A
    /// script's `Location` call stores the angle `a` as `(cos a, sin a, 0)`,
    /// so a location that was set has a vector of length 1. An unused slot
    /// is all zero. A script's `GetFacingFromLocation` turns the vector
    /// back into an angle with `atan2(y, x)`.
    pub facing: [f32; 3],
}

/// `GLOBALVARS.res`: every global variable's name and value.
///
/// The game writes every global its `globalcat.2da` declares. It writes
/// them in the order of the slots of its own hash table. That order is not
/// the table's order and not alphabetical, and a mod that adds globals
/// changes it. So the reader pairs value number `i` with name number `i`
/// of the same kind in this file's own catalog. A global must be found by
/// its name, never by its position.
///
/// Each list of values must have at least one value for each name. A
/// longer list is read, and its extra values are ignored, because a save
/// from a modded game or a save editor can have one. A shorter list is a
/// fault that names the field.
#[derive(Debug, Clone, PartialEq)]
pub struct Globals {
    /// `CatBoolean` and `ValBoolean`. The values are packed eight to a
    /// byte, and the first name is the highest bit of the first byte. The
    /// game writes `count / 8 + 1` bytes, rounded down before the 1 is
    /// added, so a count that is a multiple of 8 has one unused byte at the
    /// end. The reader needs only the bytes that have a bit for each name.
    pub booleans: Vec<(String, bool)>,
    /// `CatNumber` and `ValNumber`, one byte for each name. A script reads
    /// the byte as a signed number, so a stored 254 is -2.
    pub numbers: Vec<(String, i8)>,
    /// `CatLocation` and `ValLocation`. Each location has 24 bytes, three
    /// floats of position and three of facing. `ValLocation` has room for
    /// 100 locations, which is 2,400 bytes.
    pub locations: Vec<(String, Location)>,
    /// `CatString` and `ValString`, one string for each name.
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
        let bits = values(
            file,
            root,
            "ValBoolean",
            booleans.len(),
            booleans.len().div_ceil(8),
        )?;
        let numbers = names("CatNumber");
        let bytes = values(file, root, "ValNumber", numbers.len(), numbers.len())?;
        let locations = names("CatLocation");
        let places = values(
            file,
            root,
            "ValLocation",
            locations.len(),
            locations.len().saturating_mul(LOCATION_BYTES),
        )?;
        let strings = names("CatString");
        let texts = root.list("ValString");
        if texts.len() < strings.len() {
            return Err(short(
                file,
                "ValString",
                "strings",
                strings.len(),
                texts.len(),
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
                        facing: [float(12), float(16), float(20)],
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

/// The bytes of VOID field `label`, which has the values of `names` names
/// and must have at least `needed` bytes. Extra bytes are left for the
/// caller to ignore. A missing field is a fault, unless there are no names
/// and so no values to read.
fn values<'a>(
    file: &str,
    node: &'a GffStruct,
    label: &str,
    names: usize,
    needed: usize,
) -> Part<&'a [u8]> {
    let Some(bytes) = void(file, node, label)? else {
        return match names {
            0 => Ok(&[]),
            _ => Err(SaveError::field(file, label, Problem::Missing)),
        };
    };
    if bytes.len() < needed {
        return Err(short(file, label, "bytes", needed, bytes.len()));
    }
    Ok(bytes)
}

/// Field `label` has `found` of `unit`, fewer than the `needed` its names
/// need.
fn short(file: &str, label: &str, unit: &'static str, needed: usize, found: usize) -> SaveError {
    SaveError::field(
        file,
        label,
        Problem::Length {
            unit,
            expected: needed as u64,
            found: found as u64,
            exact: false,
        },
    )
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
    /// `PT_PAZAAKCARDS`'s `PT_PAZAAKCOUNT`: how many of each pazaak card
    /// the player has, the cards the player started with included. Entries
    /// 0 to 5 are +1 to +6, 6 to 11 are -1 to -6, and 12 to 17 are ±1 to
    /// ±6. KOTOR 2 adds 18 Tie Breaker, 19 Double, 20 Flip 2 and 4, 21 Flip
    /// 3 and 6, and 22 ±1 or ±2. The list's last entry is not a card, and
    /// it is left out here (`pazaak_cheat_used`).
    pub pazaak_cards: Vec<i64>,
    /// The last entry of `PT_PAZAAKCARDS`. It is a BYTE where the other
    /// entries are INTs, and it is not a card. The K1 code writes the
    /// party's cheat flag there, the same flag as `PT_CHEAT_USED`.
    pub pazaak_cheat_used: bool,
    /// `PT_PAZSIDELIST`'s `PT_PAZSIDECARD`: the last side deck the player
    /// chose, with -1 for an empty place.
    pub pazaak_side_deck: Vec<i64>,
    /// `FORFEITVIOL`, a pazaak forfeit setting. KOTOR 2 writes it into the
    /// last struct of `PT_PAZSIDELIST`, and the reader reads it there.
    pub forfeit_violation: Option<i64>,
    /// `FORFEITCONDS`, a pazaak forfeit setting. KOTOR 2 writes it into the
    /// last struct of `PT_PAZSIDELIST`, and the reader reads it there.
    pub forfeit_conditions: Option<i64>,
    /// `PT_TUT_WND_SHOWN`: 6 bytes in K1 and 33 in KOTOR 2.
    pub tutorials: Vec<u8>,
    /// `PT_LAST_GUI_PNL`.
    pub last_gui_panel: i64,
    /// `PT_COST_MULT_LIS`'s `PT_COST_MULT_VAL`. The label is cut short at
    /// 16 characters in the files.
    ///
    /// KOTOR 2 writes several single values into the last struct of this
    /// list, and never into the root. They are `PT_DISABLEMAP`,
    /// `PT_DISABLEREGEN`, and the messages and sounds that wait to be shown
    /// (`XP`, `CREDITS`, `JOURNAL` and others). The reader reads the first
    /// two, and the others stay in `raw`.
    pub cost_multipliers: Vec<f32>,
    /// `PT_DISABLEMAP`, from the last struct of `PT_COST_MULT_LIS`. Only
    /// KOTOR 2 writes it.
    pub disable_map: Option<bool>,
    /// `PT_DISABLEREGEN`, from the last struct of `PT_COST_MULT_LIS`. Only
    /// KOTOR 2 writes it.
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
        let (cheat, cards) = match root.list("PT_PAZAAKCARDS").split_last() {
            Some((last, cards)) => (Some(last), cards),
            None => (None, &[][..]),
        };
        let costs_last = root.list(COST_MULTIPLIERS).last();
        let side_last = root.list("PT_PAZSIDELIST").last();
        let last_int =
            |last: Option<&GffStruct>, label: &str| last.and_then(|node| node.int(label));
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
            pazaak_cards: cards
                .iter()
                .map(|node| int(node, "PT_PAZAAKCOUNT"))
                .collect(),
            pazaak_cheat_used: cheat.is_some_and(|node| flag(node, "PT_PAZAAKCOUNT")),
            pazaak_side_deck: numbers("PT_PAZSIDELIST", "PT_PAZSIDECARD"),
            forfeit_violation: last_int(side_last, "FORFEITVIOL"),
            forfeit_conditions: last_int(side_last, "FORFEITCONDS"),
            tutorials: void(file, root, "PT_TUT_WND_SHOWN")?
                .unwrap_or(&[])
                .to_vec(),
            last_gui_panel: int(root, "PT_LAST_GUI_PNL"),
            cost_multipliers: root
                .list(COST_MULTIPLIERS)
                .iter()
                .map(|node| node.float("PT_COST_MULT_VAL").unwrap_or(1.0))
                .collect(),
            disable_map: last_int(costs_last, "PT_DISABLEMAP").map(|value| value != 0),
            disable_regen: last_int(costs_last, "PT_DISABLEREGEN").map(|value| value != 0),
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
