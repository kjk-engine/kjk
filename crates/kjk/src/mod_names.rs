//! The names in a mod's records. A record names other files of the game, such
//! as the script of a line in a conversation. `kjk mod check` looks for a file
//! with each name.

use std::cell::OnceCell;
use std::collections::{BTreeMap, BTreeSet};

use fmt_odyssey::ResType;
use fmt_odyssey::gff::Gff;
use kjk_game::viewer;
use mod_assets::Failure;
use record::{FieldOp, FieldValue, RecordId, RecordPatch};
use vfs::resolver::Resolver;
use vfs::{DirIndex, Discovery};

use crate::mod_checks::Checked;

/// What a field of a record names.
struct Kind {
    restype: ResType,
    /// The kind in a message, such as "script".
    what: &'static str,
    /// Where a mod has a file of this kind.
    folder: &'static str,
    /// The endings of the files, the usual one first.
    endings: &'static [&'static str],
}

const fn kind(restype: ResType, what: &'static str, ending: &'static [&'static str]) -> Kind {
    Kind {
        restype,
        what,
        folder: "override",
        endings: ending,
    }
}

const SCRIPT: Kind = kind(ResType::NCS, "script", &["nss", "ncs"]);
const CONVERSATION: Kind = kind(ResType::DLG, "conversation", &["dlg"]);
const ITEM: Kind = kind(ResType::UTI, "item", &["uti"]);
const PICTURE: Kind = Kind {
    folder: "textures",
    ..kind(ResType::TPC, "picture", &["png", "tga", "tpc"])
};

/// The lists of an area and what stands in them.
const PLACED: [(&str, Kind); 8] = [
    ("Creature List", kind(ResType::UTC, "character", &["utc"])),
    ("Door List", kind(ResType::UTD, "door", &["utd"])),
    ("Encounter List", kind(ResType::UTE, "encounter", &["ute"])),
    ("Placeable List", kind(ResType::UTP, "object", &["utp"])),
    ("SoundList", kind(ResType::UTS, "sound source", &["uts"])),
    ("StoreList", kind(ResType::UTM, "shop", &["utm"])),
    ("TriggerList", kind(ResType::UTT, "trigger", &["utt"])),
    ("WaypointList", kind(ResType::UTW, "waypoint", &["utw"])),
];

/// The columns of tables that name pictures. `kjk mod check` looks at the
/// scripts of powers when it compiles the mod's scripts.
const COLUMNS: [(&str, &str, Kind); 2] =
    [("feat", "icon", PICTURE), ("spells", "iconresref", PICTURE)];

/// The fields of conversations that name scripts. The names of all other
/// fields with scripts start with `Script` or `On`.
const DIALOG_SCRIPTS: [&str; 4] = ["Active", "Active2", "EndConverAbort", "EndConversation"];

/// What the field `field` of a game file names. `list` is the list that the
/// field stands in.
fn named_by(field: &str, list: Option<&str>) -> Option<&'static Kind> {
    let on_something = |field: &str| {
        let after = field.strip_prefix("Mod_").unwrap_or(field);
        let event = after
            .strip_prefix("On")
            .and_then(|rest| rest.chars().next());
        event.is_some_and(|first| first.is_ascii_uppercase())
    };
    match field {
        "Conversation" => Some(&CONVERSATION),
        "InventoryRes" | "EquippedRes" => Some(&ITEM),
        "TemplateResRef" | "ResRef" => {
            let list = list?;
            PLACED
                .iter()
                .find(|(name, _)| *name == list)
                .map(|(_, kind)| kind)
        }
        _ if DIALOG_SCRIPTS.contains(&field)
            || field.starts_with("Script")
            || on_something(field) =>
        {
            Some(&SCRIPT)
        }
        _ => None,
    }
}

/// One name in a record, and the field with it.
struct Named<'a> {
    field: &'a str,
    name: &'a str,
    kind: &'static Kind,
}

/// The values of a field that a record sets or adds.
pub(crate) fn values(op: &FieldOp) -> &[FieldValue] {
    match op {
        FieldOp::Set(value) => std::slice::from_ref(value),
        FieldOp::ListMut { add, .. } => add,
        FieldOp::Clear => &[],
    }
}

/// Runs `see` for every table in `value`, each with the list that it stands
/// in.
fn each_table<'a>(
    list: Option<&'a str>,
    value: &'a FieldValue,
    see: &mut dyn FnMut(Option<&'a str>, &'a BTreeMap<String, FieldValue>),
) {
    match value {
        FieldValue::Table(fields) => {
            see(list, fields);
            for (field, value) in fields {
                each_table(Some(field), value, see);
            }
        }
        FieldValue::Array(values) => {
            for value in values {
                each_table(list, value, see);
            }
        }
        _ => {}
    }
}

/// Every name of another file in `patch`.
fn names_in<'a>(patch: &'a RecordPatch) -> Vec<Named<'a>> {
    let table = match &patch.record {
        RecordId::TwoDa { table, .. } => Some(table.as_str()),
        RecordId::Custom { .. } | RecordId::Content { .. } => return Vec::new(),
        RecordId::OverrideGff { .. } | RecordId::ModuleGff { .. } => None,
    };
    let kind = |list: Option<&str>, field: &str| match table {
        Some(table) => COLUMNS
            .iter()
            .find(|(of, column, _)| *of == table && *column == field)
            .map(|(_, _, kind)| kind),
        None => named_by(field, list),
    };
    let mut found = Vec::new();
    let mut note = |list: Option<&str>, field: &'a str, value: &'a FieldValue| {
        if let FieldValue::Str(name) = value
            && !name.is_empty()
            && name != "****"
            && let Some(kind) = kind(list, field)
        {
            found.push(Named { field, name, kind });
        }
    };
    for (field, op) in &patch.fields {
        for value in values(op) {
            note(None, field, value);
            each_table(Some(field), value, &mut |list, fields| {
                for (field, value) in fields {
                    note(list, field, value);
                }
            });
        }
    }
    found
}

/// The animations of the game that the seats of a vehicle, a mount or an object in `patch` name,
/// each with its field, and that are not in `known`. The name of an animation of a mod has a
/// colon, and `crate::cli_mod_records` looks at those without the game.
pub(crate) fn unknown_animations<'a>(
    patch: &'a RecordPatch,
    known: &BTreeSet<String>,
) -> Vec<(&'a str, &'a str)> {
    if !matches!(
        patch.record.content_kind(),
        Some("vehicle" | "mount" | "object")
    ) {
        return Vec::new();
    }
    let mut found = Vec::new();
    let mut note = |field: &'a str, value: &'a FieldValue| {
        let field = field.rsplit('.').next().unwrap_or(field);
        if let FieldValue::Str(name) = value
            && matches!(field, "pose" | "enter" | "leave")
            && !name.contains(':')
            && !known.contains(&name.to_ascii_lowercase())
        {
            found.push((field, name.as_str()));
        }
    };
    let is_of_seats = |field: &str| field.split('.').next() == Some("seats");
    for (field, op) in patch.fields.iter().filter(|(field, _)| is_of_seats(field)) {
        for value in values(op) {
            note(field, value);
            each_table(None, value, &mut |_, fields| {
                for (field, value) in fields {
                    note(field, value);
                }
            });
        }
    }
    found
}

/// Something that a mod puts into an area.
pub(crate) struct Placed {
    pub(crate) module: String,
    /// The type of the template, such as `.utc` for a character.
    pub(crate) kind: ResType,
    pub(crate) template: String,
    /// The place, in metres.
    pub(crate) at: [f32; 3],
}

/// What `patch` puts into the area of a module.
pub(crate) fn placed(patch: &RecordPatch) -> Vec<Placed> {
    let RecordId::ModuleGff { module, .. } = &patch.record else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for (list, kind) in &PLACED {
        for value in patch.fields.get(*list).into_iter().flat_map(values) {
            each_table(Some(list), value, &mut |_, fields| {
                let place = |axis: &str| {
                    let long = format!("{axis}Position");
                    match fields.get(&long).or_else(|| fields.get(axis)) {
                        Some(FieldValue::Float(at)) => Some(*at as f32),
                        Some(FieldValue::Int(at)) => Some(*at as f32),
                        _ => None,
                    }
                };
                let template = fields
                    .get("TemplateResRef")
                    .or_else(|| fields.get("ResRef"));
                if let (Some(FieldValue::Str(template)), Some(x), Some(y), Some(z)) =
                    (template, place("X"), place("Y"), place("Z"))
                {
                    found.push(Placed {
                        module: module.clone(),
                        kind: kind.restype,
                        template: template.to_ascii_lowercase(),
                        at: [x, y, z],
                    });
                }
            });
        }
    }
    found
}

/// The journal entries that a conversation writes, each with the quest's tag
/// and the entry's number.
fn entries_in(patch: &RecordPatch) -> Vec<(&str, i64)> {
    let mut found = Vec::new();
    for value in patch.fields.values().flat_map(values) {
        each_table(None, value, &mut |_, line| {
            if let (Some(FieldValue::Str(quest)), Some(FieldValue::Int(entry))) =
                (line.get("Quest"), line.get("QuestEntry"))
                && !quest.is_empty()
            {
                found.push((quest.as_str(), *entry));
            }
        });
    }
    found
}

/// The names of the game's animations, in small letters.
fn read_animations(resolver: &Resolver) -> BTreeSet<String> {
    let rows = asset_odyssey::creature::animation_rows(&viewer::ResolverSource(resolver));
    rows.into_iter().map(|(name, _)| name).collect()
}

/// The numbers of the entries of each quest in the journal, by the quest's
/// tag in small letters.
fn read_journal(resolver: &Resolver) -> BTreeMap<String, BTreeSet<i64>> {
    let journal = resolver.read("global", ResType::JRL);
    let journal = journal.and_then(|bytes| Gff::parse(&bytes).ok());
    let quests = journal.iter().flat_map(|gff| gff.root.list("Categories"));
    quests
        .filter_map(|quest| {
            let entries = quest.list("EntryList").iter();
            Some((
                quest.resref("Tag")?,
                entries.filter_map(|entry| entry.int("ID")).collect(),
            ))
        })
        .collect()
}

/// What is wrong when the journal does not have the entry `entry` of `quest`.
fn entry_missing(
    journal: &BTreeMap<String, BTreeSet<i64>>,
    quest: &str,
    entry: i64,
) -> Option<String> {
    let Some(entries) = journal.get(&quest.to_ascii_lowercase()) else {
        return Some(format!(
            "Quest names the quest {quest:?}, which is not in the journal. Use the Tag of a quest in records/quests.rec.toml"
        ));
    };
    if entries.contains(&entry) {
        return None;
    }
    let known: Vec<String> = entries.iter().map(i64::to_string).collect();
    Some(format!(
        "QuestEntry is {entry}, but the quest {quest:?} has only the entries {}",
        known.join(", ")
    ))
}

/// The files that a mod's records can name.
struct Files<'a> {
    checked: &'a Checked<'a>,
    resolver: &'a Resolver,
    discovery: &'a Discovery,
    /// Every name in the modules of the game. A name is looked up there only
    /// when the files for the whole game do not have it, because reading the
    /// modules takes most of a second.
    modules: OnceCell<BTreeSet<(String, ResType)>>,
}

impl Files<'_> {
    fn has(&self, name: &str, kind: &Kind) -> bool {
        if kind.folder == PICTURE.folder {
            return viewer::texture_arc(self.resolver, name).is_some();
        }
        let name = name.to_ascii_lowercase();
        let own = kind
            .endings
            .iter()
            .any(|ending| self.checked.has_file(&format!("{name}.{ending}")));
        own || self.resolver.find(&name, kind.restype).is_some()
            || self.in_modules().contains(&(name, kind.restype))
    }

    fn in_modules(&self) -> &BTreeSet<(String, ResType)> {
        self.modules.get_or_init(|| {
            let install = self.discovery.get(self.checked.manifest.game);
            let index = install.and_then(|found| DirIndex::of_install(found).ok());
            let layers = index.map(|index| self.resolver.every_layer(&index));
            let layers = layers.into_iter().flatten();
            layers
                .flat_map(|layer| layer.resources.keys().cloned().collect::<Vec<_>>())
                .collect()
        })
    }
}

/// The names in the records of `checked` that no file of the mod or of the
/// game has, the journal entries that no quest has, and the animations of
/// seats that the game does not have. `resolver` finds the
/// files of the game with the mod over them.
pub fn names_checked(
    checked: &Checked,
    resolver: &Resolver,
    discovery: &Discovery,
) -> Vec<Failure> {
    let files = Files {
        checked,
        resolver,
        discovery,
        modules: OnceCell::new(),
    };
    let journal = OnceCell::new();
    let animations = OnceCell::new();
    let mut found = Vec::new();
    for (_, patch) in checked.patches {
        let failure = |field: &str, name: &str, why: String| {
            let file = checked.own_path(&patch.source_file).to_string();
            let quoted = format!("{name:?}");
            let line = checked.line(&file, &patch.record.to_string(), &|line| {
                line.contains(field) && line.contains(&quoted)
            });
            Failure { file, line, why }
        };
        let mut seen = BTreeSet::new();
        for Named { field, name, kind } in names_in(patch) {
            if !seen.insert((field, name)) || files.has(name, kind) {
                continue;
            }
            let Kind {
                what,
                folder,
                endings,
                ..
            } = kind;
            let why = format!(
                "{field} names the {what} {name:?}, which neither the mod nor the game has. Check the spelling, or add the {what} as {folder}/{name}.{}",
                endings[0]
            );
            found.push(failure(field, name, why));
        }
        if patch.record.is_content() {
            let known = animations.get_or_init(|| read_animations(resolver));
            for (field, name) in unknown_animations(patch, known) {
                if !seen.insert((field, name)) {
                    continue;
                }
                let why = format!(
                    "{field} names the animation {name:?}, which is no row of animations.2da. The id of an animation of a mod has a colon, such as my-mod:anim/sit"
                );
                found.push(failure(field, name, why));
            }
        }
        let entries: BTreeSet<_> = entries_in(patch).into_iter().collect();
        for (quest, entry) in entries {
            let journal = journal.get_or_init(|| read_journal(resolver));
            if let Some(why) = entry_missing(journal, quest, entry) {
                found.push(failure("Quest", quest, why));
            }
        }
    }
    found
}
