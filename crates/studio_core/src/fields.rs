//! The fields of a creature's, a store's and an encounter's template that
//! the editor changes beyond its scripts: its numbers (`NUMBERS`), its name,
//! and its lists (a creature's classes, powers, feats, skills and
//! equipment, a store's stock, an encounter's creatures).
//!
//! Each field here is one kjk reads when it makes the object
//! (`session::sheets` for a creature, `session::items` for a store's stock
//! and terms, `asset_odyssey::module`'s `EncounterIr` for an encounter), so
//! a change shows in play.

use fmt_odyssey::ResType;
use fmt_odyssey::gff::{Gff, GffField, GffStruct, GffValue, LocString};

use crate::git::RESREF_LEN;

/// How a number is stored in a template.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Store {
    Byte,
    Word,
    Short,
    Int,
    Dword,
    Float,
}

/// A number of a template the editor changes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Number {
    /// The template's field.
    pub label: &'static str,
    /// What the editor calls it.
    pub shown: &'static str,
    /// How it is stored where the template does not have it yet.
    pub store: Store,
    pub min: f64,
    pub max: f64,
    /// The 2DA whose rows it names (`appearance`, `repute`), if any.
    pub table: Option<&'static str>,
    /// A switch (0 or 1), shown as a check box.
    pub switch: bool,
    pub hint: &'static str,
}

const fn number(
    label: &'static str,
    shown: &'static str,
    store: Store,
    (min, max): (f64, f64),
    hint: &'static str,
) -> Number {
    Number {
        label,
        shown,
        store,
        min,
        max,
        table: None,
        switch: false,
        hint,
    }
}

const fn row(
    label: &'static str,
    shown: &'static str,
    store: Store,
    table: &'static str,
    hint: &'static str,
) -> Number {
    Number {
        label,
        shown,
        store,
        min: 0.0,
        // A table's row is as high as its field holds. A row kept in one
        // byte (a creature's race) was let up to 65535, and one over 255
        // was stored as 255.
        max: match store {
            Store::Byte => 255.0,
            _ => 65535.0,
        },
        table: Some(table),
        switch: false,
        hint,
    }
}

const fn switch(label: &'static str, shown: &'static str, hint: &'static str) -> Number {
    Number {
        label,
        shown,
        store: Store::Byte,
        min: 0.0,
        max: 1.0,
        table: None,
        switch: true,
        hint,
    }
}

/// A creature's numbers.
pub const CREATURE: [Number; 22] = [
    row(
        "Appearance_Type",
        "Appearance",
        Store::Word,
        "appearance",
        "Visual model, scale, and base movement speed.",
    ),
    row(
        "FactionID",
        "Faction",
        Store::Word,
        "repute",
        "Creature allegiance; hostile factions attack on sight.",
    ),
    row(
        "Race",
        "Race",
        Store::Byte,
        "racialtypes",
        "Creature type (droids are immune to poison and some Force powers).",
    ),
    number(
        "Str",
        "Strength",
        Store::Byte,
        (1.0, 100.0),
        "Adds to melee attacks and damage.",
    ),
    number(
        "Dex",
        "Dexterity",
        Store::Byte,
        (1.0, 100.0),
        "Adds to Defense and to ranged attacks.",
    ),
    number(
        "Con",
        "Constitution",
        Store::Byte,
        (1.0, 100.0),
        "Adds hit points for each level.",
    ),
    number(
        "Int",
        "Intelligence",
        Store::Byte,
        (1.0, 100.0),
        "Adds to skills.",
    ),
    number(
        "Wis",
        "Wisdom",
        Store::Byte,
        (1.0, 100.0),
        "Adds Force points and to Force power saves.",
    ),
    number(
        "Cha",
        "Charisma",
        Store::Byte,
        (1.0, 100.0),
        "Adds Force points and to persuasion.",
    ),
    number(
        "HitPoints",
        "Base HP",
        Store::Short,
        (1.0, 32767.0),
        "Base hit points before Constitution bonus.",
    ),
    number(
        "CurrentHitPoints",
        "Current HP",
        Store::Short,
        (1.0, 32767.0),
        "Starting HP before Constitution bonus (lower than Base HP starts injured).",
    ),
    number(
        "MaxHitPoints",
        "Max HP",
        Store::Short,
        (1.0, 32767.0),
        "Maximum hit points including Constitution bonus.",
    ),
    number(
        "ForcePoints",
        "Force points",
        Store::Short,
        (0.0, 32767.0),
        "Maximum Force points.",
    ),
    number(
        "NaturalAC",
        "Natural Defense",
        Store::Byte,
        (0.0, 100.0),
        "Base Defense bonus without armor.",
    ),
    number(
        "ChallengeRating",
        "Challenge rating",
        Store::Float,
        (0.0, 100.0),
        "Combat difficulty rating (determines XP reward).",
    ),
    number(
        "WalkRate",
        "Speed",
        Store::Int,
        (0.0, 7.0),
        "Speed preset (creaturespeed.2da): 0 = PC, 1 = immobile, 2–6 = slow to fast, 7 = \
         appearance default.",
    ),
    number(
        "PerceptionRange",
        "Perception range",
        Store::Byte,
        (0.0, 20.0),
        "Sight and hearing range preset (ranges.2da).",
    ),
    number(
        "GoodEvil",
        "Alignment",
        Store::Byte,
        (0.0, 100.0),
        "0 = Dark Side, 50 = Neutral, 100 = Light Side.",
    ),
    switch("Plot", "Plot (invulnerable)", "Plot flag: takes no damage."),
    switch("Min1HP", "Min 1 HP", "Cannot drop below 1 HP in combat."),
    switch(
        "Disarmable",
        "Disarmable",
        "Weapons can be knocked out of its hands.",
    ),
    switch(
        "NoPermDeath",
        "Keep corpse",
        "Corpse does not despawn on death.",
    ),
];

/// A store's numbers.
pub const STORE: [Number; 3] = [
    number(
        "MarkUp",
        "Sell price (%)",
        Store::Int,
        (0.0, 1000.0),
        "Markup percentage on base item value (100 = normal price).",
    ),
    number(
        "MarkDown",
        "Buy price (%)",
        Store::Int,
        (0.0, 1000.0),
        "Percentage of base item value paid to the player.",
    ),
    number(
        "BuySellFlag",
        "Trade mode",
        Store::Byte,
        (0.0, 3.0),
        "1 = sell only, 2 = buy only, 3 = buy & sell.",
    ),
];

/// An encounter's numbers.
pub const ENCOUNTER: [Number; 10] = [
    switch(
        "Active",
        "Active",
        "If unchecked, stays inactive until enabled by script.",
    ),
    row(
        "DifficultyIndex",
        "Difficulty",
        Store::Int,
        "encdifficulty",
        "Encounter scaling tier (encdifficulty.2da).",
    ),
    number(
        "MaxCreatures",
        "Max creatures",
        Store::Int,
        (1.0, 64.0),
        "Maximum creatures spawned at once.",
    ),
    number(
        "RecCreatures",
        "Min creatures",
        Store::Int,
        (1.0, 64.0),
        "Minimum creatures spawned.",
    ),
    switch(
        "PlayerOnly",
        "Player only",
        "Only triggered by the player's party, not NPCs.",
    ),
    switch(
        "Reset",
        "Resets",
        "Allow encounter to reset after all spawned creatures are defeated.",
    ),
    number(
        "ResetTime",
        "Reset delay (s)",
        Store::Int,
        (0.0, 32000.0),
        "Cooldown in seconds before respawning.",
    ),
    number(
        "Respawns",
        "Max respawns",
        Store::Int,
        (-1.0, 1000.0),
        "Times this encounter can respawn (-1 = unlimited).",
    ),
    switch(
        "SpawnOption",
        "Repeatable",
        "Must be enabled for the encounter to respawn more than once.",
    ),
    row(
        "Faction",
        "Faction",
        Store::Dword,
        "repute",
        "Faction assigned to spawned creatures.",
    ),
];

/// A door's numbers. A door is read whole from its GIT entry, so they are
/// changed there (`apply_door`), and an entry that lacks one takes it from
/// the door's template.
pub const DOOR: [Number; 9] = [
    switch("Locked", "Locked", "Starts locked."),
    switch(
        "Lockable",
        "Lockable",
        "Can be re-locked after being opened.",
    ),
    switch(
        "KeyRequired",
        "Key required",
        "Cannot be picked with Security; requires its key or a script.",
    ),
    number(
        "OpenLockDC",
        "Unlock DC",
        Store::Byte,
        (0.0, 255.0),
        "Security check difficulty to pick the lock.",
    ),
    switch(
        "Plot",
        "Plot (unbreakable)",
        "Plot flag: takes no damage and cannot be bashed open.",
    ),
    switch(
        "Min1HP",
        "Min 1 HP",
        "Cannot drop below 1 HP (cannot be bashed open).",
    ),
    number(
        "Hardness",
        "Hardness",
        Store::Byte,
        (0.0, 255.0),
        "Flat damage reduction subtracted from every hit.",
    ),
    number(
        "HP",
        "Max HP",
        Store::Short,
        (1.0, 32000.0),
        "Total damage required to bash the door open.",
    ),
    number(
        "CurrentHP",
        "Current HP",
        Store::Short,
        (1.0, 32000.0),
        "Starting hit points.",
    ),
];

/// `OpenLockDiff` value (`PLAIN_CLASS = 4`) required in TSL so `OpenLockDC`
/// takes effect instead of being ignored as unrated (finding 33).
pub const TSL_PLAIN_LOCK_DIFF: u8 = 4;

/// Makes `change` in a door's GIT entry or `.utd` template `item`: one of
/// `DOOR`'s numbers. When `tsl` is true and `OpenLockDC` is set, also sets
/// `OpenLockDiff = 4` (finding 33).
pub fn apply_door_for_game(
    item: &mut GffStruct,
    change: &FieldChange,
    tsl: bool,
) -> Result<(), String> {
    let FieldChange::Number(label, value) = change else {
        return Err("only a door's numbers are changed in its entry".into());
    };
    let number = DOOR
        .iter()
        .find(|number| number.label == label)
        .ok_or_else(|| format!("{label} is not a number of a door the editor changes"))?;
    if !value.is_finite() || !(number.min..=number.max).contains(value) {
        return Err(format!(
            "{} is from {} to {}",
            number.shown, number.min, number.max
        ));
    }
    let made = stored(item.get(label), number.store, *value);
    held(number, &made, *value)?;
    set(item, label, made);
    if tsl && label == "OpenLockDC" {
        set(item, "OpenLockDiff", GffValue::Byte(TSL_PLAIN_LOCK_DIFF));
    }
    Ok(())
}

/// Makes `change` in a door's GIT entry `item`: one of `DOOR`'s numbers.
pub fn apply_door(item: &mut GffStruct, change: &FieldChange) -> Result<(), String> {
    apply_door_for_game(item, change, false)
}

/// The numbers of templates of `restype` the editor changes.
pub fn numbers(restype: ResType) -> &'static [Number] {
    match restype {
        ResType::UTD => &DOOR,
        ResType::UTC => &CREATURE,
        ResType::UTM => &STORE,
        ResType::UTE => &ENCOUNTER,
        _ => &[],
    }
}

/// The name fields of templates of `restype`: a creature's first and last
/// names, a store's and an encounter's name.
pub fn names(restype: ResType) -> &'static [(&'static str, &'static str)] {
    match restype {
        ResType::UTC => &[("FirstName", "First name"), ("LastName", "Last name")],
        ResType::UTM => &[("LocName", "Name")],
        ResType::UTE => &[("LocalizedName", "Name")],
        _ => &[],
    }
}

/// The equipment slots a creature's template fills, by slot number
/// (`Equip_ItemList`'s struct id is `1 << slot`), with their names.
pub const SLOTS: [(u8, &str); 13] = [
    (0, "Head"),
    (1, "Body"),
    (3, "Hands"),
    (4, "Right hand"),
    (5, "Left hand"),
    (7, "Left arm"),
    (8, "Right arm"),
    (9, "Implant"),
    (10, "Belt"),
    (14, "Left claw"),
    (15, "Right claw"),
    (16, "Bite"),
    (17, "Hide"),
];

/// A change to a template's fields beyond its scripts.
#[derive(Debug, Clone, PartialEq)]
pub enum FieldChange {
    /// A number of `numbers`, by its label.
    Number(String, f64),
    /// A name of `names`, by its label: the template's own text, with no
    /// talk-table line. Empty for none.
    Name(String, String),
    /// A creature's class at this place in `ClassList`, its `classes.2da`
    /// row and levels; at the list's end adds one, `None` removes it.
    Class(usize, Option<(u16, u16)>),
    /// A creature's feat (`feat.2da` row) given or taken.
    Feat(u16, bool),
    /// A Force power (`spells.2da` row) given to or taken from the class
    /// at this place in `ClassList`.
    Power(usize, u16, bool),
    /// A creature's skill rank, by its place in `SkillList` (0 Computer
    /// Use to 7 Treat Injury).
    Skill(usize, u8),
    /// The item a creature has in a slot (`SLOTS`); empty for none.
    Equip(u8, String),
    /// Whether a carried item, by its place in `ItemList`, drops when the
    /// creature dies (`Dropable`) or, in a store, never runs out
    /// (`Infinite`).
    ItemFlag(usize, &'static str, bool),
    /// An encounter's creature at this place in `CreatureList`; at the
    /// list's end adds one, `None` removes it.
    Spawn(usize, Option<Spawn>),
    /// A creature made to fight as another does: `FIGHT`'s fields are
    /// taken from that creature's template, whose root this is.
    Like(Box<GffStruct>),
}

/// What of a creature says how it fights: its classes with their levels
/// and Force powers, its feats, skills and special abilities, its six
/// attributes, its hit points and Force points, its saves, its natural
/// armour and its challenge rating. Its name, its look, its faction, its
/// scripts and what it carries are not among them.
pub const FIGHT: [&str; 20] = [
    "ClassList",
    "FeatList",
    "SkillList",
    "SpecAbilityList",
    "Str",
    "Dex",
    "Con",
    "Int",
    "Wis",
    "Cha",
    "HitPoints",
    "CurrentHitPoints",
    "MaxHitPoints",
    "ForcePoints",
    "CurrentForce",
    "fortbonus",
    "refbonus",
    "willbonus",
    "NaturalAC",
    "ChallengeRating",
];

/// A creature an encounter can spawn.
#[derive(Debug, Clone, PartialEq)]
pub struct Spawn {
    /// Its template (`.utc`).
    pub template: String,
    /// The challenge it counts for (`CR`).
    pub cr: f32,
    /// Whether it spawns once at most (`SingleSpawn`).
    pub single: bool,
}

/// The number `label` of the template; `None` where it has no such field.
pub fn number_of(gff: &Gff, label: &str) -> Option<f64> {
    match gff.root.get(label)? {
        GffValue::Float(_) => gff.root.float(label).map(f64::from),
        _ => gff.root.int(label).map(|value| value as f64),
    }
}

/// The text of the name `label`: its own text, else its talk-table line
/// through `talk`.
pub fn name_of(gff: &Gff, label: &str, talk: &dyn Fn(u32) -> Option<String>) -> String {
    match gff.root.get(label) {
        Some(GffValue::LocString(loc)) if loc.strref != u32::MAX => {
            talk(loc.strref).unwrap_or_else(String::new)
        }
        Some(GffValue::LocString(loc)) => loc
            .strings
            .first()
            .map(|(_, text)| crate::game_text(text))
            .unwrap_or_else(String::new),
        _ => String::new(),
    }
}

/// A creature's classes: each `classes.2da` row, its levels and the Force
/// powers it knows.
pub fn classes(gff: &Gff) -> Vec<(u16, u16, Vec<u16>)> {
    gff.root
        .list("ClassList")
        .iter()
        .map(|class| {
            let powers = class
                .list("KnownList0")
                .iter()
                .filter_map(|known| known.int("Spell"))
                .map(|row| row.clamp(0, 65535) as u16)
                .collect();
            (
                class.int("Class").unwrap_or(0).clamp(0, 65535) as u16,
                class.int("ClassLevel").unwrap_or(0).clamp(0, 65535) as u16,
                powers,
            )
        })
        .collect()
}

/// A creature's feats, as `feat.2da` rows.
pub fn feats(gff: &Gff) -> Vec<u16> {
    gff.root
        .list("FeatList")
        .iter()
        .filter_map(|feat| feat.int("Feat"))
        .map(|row| row.clamp(0, 65535) as u16)
        .collect()
}

/// A creature's skill ranks, in `SkillList`'s order.
pub fn skills(gff: &Gff) -> Vec<u8> {
    gff.root
        .list("SkillList")
        .iter()
        .map(|skill| skill.int("Rank").unwrap_or(0).clamp(0, 255) as u8)
        .collect()
}

/// The items a creature has in its slots: each slot number and item.
pub fn equipped(gff: &Gff) -> Vec<(u8, String)> {
    gff.root
        .list("Equip_ItemList")
        .iter()
        .filter_map(|item| {
            let slot = item.id.trailing_zeros();
            let template = item.resref("EquippedRes")?.to_ascii_lowercase();
            (slot < 32).then_some((slot as u8, template))
        })
        .collect()
}

/// Whether the carried item at `at` has the switch `label` on.
pub fn item_flag(gff: &Gff, at: usize, label: &str) -> bool {
    gff.root
        .list("ItemList")
        .get(at)
        .and_then(|item| item.int(label))
        .is_some_and(|value| value != 0)
}

/// An encounter's creatures.
pub fn spawns(gff: &Gff) -> Vec<Spawn> {
    gff.root
        .list("CreatureList")
        .iter()
        .map(|entry| Spawn {
            template: entry
                .resref("ResRef")
                .unwrap_or_else(String::new)
                .to_ascii_lowercase(),
            cr: entry.float("CR").unwrap_or(0.0),
            single: entry.int("SingleSpawn").is_some_and(|value| value != 0),
        })
        .collect()
}

fn field(label: &str, value: GffValue) -> GffField {
    GffField {
        label: label.as_bytes().to_vec(),
        value,
    }
}

fn set(item: &mut GffStruct, label: &str, value: GffValue) {
    match item
        .fields
        .iter_mut()
        .rev()
        .find(|field| field.label == label.as_bytes())
    {
        Some(field) => field.value = value,
        None => item.fields.push(field(label, value)),
    }
}

/// The list `label` of `item`, made where it has none.
fn list<'a>(item: &'a mut GffStruct, label: &str) -> &'a mut Vec<GffStruct> {
    let at = match item
        .fields
        .iter()
        .position(|field| field.label == label.as_bytes())
    {
        Some(at) => at,
        None => {
            item.fields.push(field(label, GffValue::List(Vec::new())));
            item.fields.len() - 1
        }
    };
    let slot = &mut item.fields[at];
    if !matches!(slot.value, GffValue::List(_)) {
        slot.value = GffValue::List(Vec::new());
    }
    match &mut slot.value {
        GffValue::List(items) => items,
        _ => unreachable!("set to a list above"),
    }
}

/// `value` stored as the field `was` is, else as `store` says.
fn stored(was: Option<&GffValue>, store: Store, value: f64) -> GffValue {
    let whole = value.round();
    match (was, store) {
        (Some(GffValue::Byte(_)), _) | (None, Store::Byte) => GffValue::Byte(whole as u8),
        (Some(GffValue::Char(_)), _) => GffValue::Char(whole as i8),
        (Some(GffValue::Word(_)), _) | (None, Store::Word) => GffValue::Word(whole as u16),
        (Some(GffValue::Short(_)), _) | (None, Store::Short) => GffValue::Short(whole as i16),
        (Some(GffValue::Dword(_)), _) | (None, Store::Dword) => GffValue::Dword(whole as u32),
        (Some(GffValue::Int(_)), _) | (None, Store::Int) => GffValue::Int(whole as i32),
        (Some(GffValue::Float(_)), _) | (None, Store::Float) => {
            GffValue::Float((value as f32).to_bits())
        }
        // A field stored some other way is written as the table says.
        (Some(_), Store::Byte) => GffValue::Byte(whole as u8),
        (Some(_), Store::Word) => GffValue::Word(whole as u16),
        (Some(_), Store::Short) => GffValue::Short(whole as i16),
        (Some(_), Store::Dword) => GffValue::Dword(whole as u32),
        (Some(_), Store::Int) => GffValue::Int(whole as i32),
        (Some(_), Store::Float) => GffValue::Float((value as f32).to_bits()),
    }
}

/// Refuses the number `value` of `asked` when the kind of field `made`
/// (what `stored` wrote of it) does not hold it. `stored` keeps the kind
/// the template stores the field as, which may hold less than the editor's
/// own range for it (a faction kept in one byte). The number was then cut
/// to the nearest the field holds, and nothing said so.
fn held(asked: &Number, made: &GffValue, value: f64) -> Result<(), String> {
    let (least, most) = match made {
        GffValue::Byte(_) => (0.0, 255.0),
        GffValue::Char(_) => (-128.0, 127.0),
        GffValue::Word(_) => (0.0, 65535.0),
        GffValue::Short(_) => (-32768.0, 32767.0),
        GffValue::Dword(_) => (0.0, f64::from(u32::MAX)),
        GffValue::Int(_) => (f64::from(i32::MIN), f64::from(i32::MAX)),
        _ => return Ok(()),
    };
    if (least..=most).contains(&value.round()) {
        return Ok(());
    }
    Err(format!(
        "{} is stored in this template as a number from {least} to {most}",
        asked.shown
    ))
}

/// The most levels a class has: what its field (`ClassLevel`) holds.
pub const MOST_LEVELS: u16 = 32767;

fn template_name(name: &str, what: &str) -> Result<String, String> {
    if name.is_empty() || name.len() > RESREF_LEN {
        return Err(format!("{name:?} is not {what}'s name"));
    }
    Ok(name.to_ascii_lowercase())
}

/// Makes `change` in `gff`, a template of `restype`.
pub fn apply(gff: &mut Gff, restype: ResType, change: &FieldChange) -> Result<(), String> {
    let creature = restype == ResType::UTC;
    let only_creature = || -> Result<(), String> {
        if creature {
            Ok(())
        } else {
            Err("only a creature has classes, feats, powers, skills and equipment".into())
        }
    };
    let root = &mut gff.root;
    match change {
        FieldChange::Number(label, value) => {
            let number = numbers(restype)
                .iter()
                .find(|number| number.label == label)
                .ok_or_else(|| format!("{label} is not a number the editor changes here"))?;
            if !(number.min..=number.max).contains(value) {
                return Err(format!(
                    "{} is from {} to {}",
                    number.shown, number.min, number.max
                ));
            }
            let made = stored(root.get(label), number.store, *value);
            held(number, &made, *value)?;
            let value = made;
            set(root, label, value);
        }
        FieldChange::Name(label, text) => {
            if !names(restype).iter().any(|(name, _)| name == label) {
                return Err(format!("{label} is not a name of this template"));
            }
            let strings = if text.is_empty() {
                Vec::new()
            } else {
                vec![(0, crate::game_bytes(text))]
            };
            set(
                root,
                label,
                GffValue::LocString(LocString {
                    strref: u32::MAX,
                    strings,
                }),
            );
        }
        FieldChange::Class(at, class) => {
            only_creature()?;
            // The levels are kept as a signed number of 16 bits. One over
            // 32767 was written as a negative number, and 0 was taken.
            if let Some((_, levels)) = class
                && !(1..=MOST_LEVELS).contains(levels)
            {
                return Err(format!("a class has 1 to {MOST_LEVELS} levels"));
            }
            let classes = list(root, "ClassList");
            match (class, *at) {
                (None, at) if at < classes.len() => {
                    classes.remove(at);
                }
                (None, at) => return Err(format!("there is no class {at}")),
                (Some(_), _) if *at == classes.len() && classes.len() >= 3 => {
                    return Err("a creature has three classes at most".into());
                }
                (Some((row, levels)), at) if at < classes.len() => {
                    let class = &mut classes[at];
                    set(class, "Class", GffValue::Int(i32::from(*row)));
                    set(class, "ClassLevel", GffValue::Short(*levels as i16));
                }
                (Some((row, levels)), at) if at == classes.len() => {
                    classes.push(GffStruct {
                        id: 2,
                        fields: vec![
                            field("Class", GffValue::Int(i32::from(*row))),
                            field("ClassLevel", GffValue::Short(*levels as i16)),
                            field("KnownList0", GffValue::List(Vec::new())),
                        ],
                    });
                }
                (Some(_), at) => return Err(format!("there is no class {at}")),
            }
        }
        FieldChange::Feat(row, on) => {
            only_creature()?;
            let feats = list(root, "FeatList");
            let has = feats
                .iter()
                .position(|feat| feat.int("Feat") == Some(i64::from(*row)));
            match (has, on) {
                (None, true) => feats.push(GffStruct {
                    id: 1,
                    fields: vec![field("Feat", GffValue::Word(*row))],
                }),
                (Some(at), false) => {
                    feats.remove(at);
                }
                _ => {}
            }
        }
        FieldChange::Power(class, row, on) => {
            only_creature()?;
            let classes = list(root, "ClassList");
            let class = classes
                .get_mut(*class)
                .ok_or_else(|| format!("there is no class {class}"))?;
            let known = list(class, "KnownList0");
            let has = known
                .iter()
                .position(|power| power.int("Spell") == Some(i64::from(*row)));
            match (has, on) {
                (None, true) => known.push(GffStruct {
                    id: 3,
                    fields: vec![
                        field("Spell", GffValue::Word(*row)),
                        field("SpellFlags", GffValue::Byte(1)),
                        field("SpellMetaMagic", GffValue::Byte(0)),
                    ],
                }),
                (Some(at), false) => {
                    known.remove(at);
                }
                _ => {}
            }
        }
        FieldChange::Skill(at, rank) => {
            only_creature()?;
            if *at >= 8 {
                return Err(format!("there is no skill {at}: the games have 8"));
            }
            let skills = list(root, "SkillList");
            while skills.len() <= *at {
                skills.push(GffStruct {
                    id: 0,
                    fields: vec![field("Rank", GffValue::Byte(0))],
                });
            }
            set(&mut skills[*at], "Rank", GffValue::Byte(*rank));
        }
        FieldChange::Equip(slot, item) => {
            only_creature()?;
            if !SLOTS.iter().any(|(known, _)| known == slot) {
                return Err(format!("{slot} is not an equipment slot"));
            }
            let id = 1u32 << slot;
            let worn = list(root, "Equip_ItemList");
            worn.retain(|held| held.id != id);
            if !item.is_empty() {
                let item = template_name(item, "an item template")?;
                worn.push(GffStruct {
                    id,
                    fields: vec![
                        field("EquippedRes", GffValue::ResRef(item.into_bytes())),
                        field("Dropable", GffValue::Byte(0)),
                    ],
                });
                worn.sort_by_key(|held| held.id);
            }
        }
        FieldChange::ItemFlag(at, label, on) => {
            let allowed = match restype {
                ResType::UTC | ResType::UTP => *label == "Dropable",
                ResType::UTM => *label == "Infinite",
                _ => false,
            };
            if !allowed {
                return Err(format!("{label} is not an item switch of this template"));
            }
            let items = list(root, "ItemList");
            let item = items
                .get_mut(*at)
                .ok_or_else(|| format!("there is no item {at}"))?;
            set(item, label, GffValue::Byte(u8::from(*on)));
        }
        FieldChange::Like(other) => {
            only_creature()?;
            for label in FIGHT {
                if let Some(value) = other.get(label) {
                    set(root, label, value.clone());
                }
            }
        }
        FieldChange::Spawn(at, spawn) => {
            if restype != ResType::UTE {
                return Err("only an encounter spawns creatures".into());
            }
            let creatures = list(root, "CreatureList");
            match (spawn, *at) {
                (None, at) if at < creatures.len() => {
                    creatures.remove(at);
                }
                (Some(spawn), at) if at <= creatures.len() => {
                    if !spawn.cr.is_finite() || spawn.cr < 0.0 {
                        return Err("a challenge rating is a number of 0 or more".into());
                    }
                    let template = template_name(&spawn.template, "a creature template")?;
                    let made = GffStruct {
                        id: 0,
                        fields: vec![
                            field("ResRef", GffValue::ResRef(template.into_bytes())),
                            field("CR", GffValue::Float(spawn.cr.to_bits())),
                            field("SingleSpawn", GffValue::Byte(u8::from(spawn.single))),
                            field("Appearance", GffValue::Int(0)),
                        ],
                    };
                    if at == creatures.len() {
                        creatures.push(made);
                    } else {
                        // Keeps what else the entry holds (its appearance).
                        let entry = &mut creatures[at];
                        for field in made.fields.into_iter().take(3) {
                            let label = String::from_utf8_lossy(&field.label).into_owned();
                            set(entry, &label, field.value);
                        }
                    }
                }
                (_, at) => return Err(format!("there is no creature {at}")),
            }
        }
    }
    Ok(())
}
