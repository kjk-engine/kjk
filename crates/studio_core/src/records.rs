//! The records of new content in a mod, such as its vehicles, as kjk Studio
//! changes them.
//!
//! [`ContentMod`] keeps the text of every record file as the modder wrote it, and
//! puts each change into that text. Comments and the order of the fields stay as they
//! are. After each change it checks the records of the mod together with those of
//! kjk, as `kjk mod check` does.
//!
//! A field is named by its path, as in the messages of that check: `seats.pilot.at`,
//! or `hull[2].half` for a box in the list of the hull.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use record::{
    ContentRecords, ModManifest, ModSource, RECORD_SCHEMA, RecordId, RecordPatch, RecordProblem,
    mod_files_in, mod_record_files_in, parse_record_toml,
};
use record_types::{CatalogError, FieldError, FieldShape, Shape, Value as Json, join};
use sim_core::{InternId, Medium, PartInstanceId};
use sim_world::craft::RigidState;
use sim_world::engine::Engine;
use toml_edit::{Array, DocumentMut, InlineTable, Item, Table, Value};
use vehicle_api::records::{
    DAMAGE_TYPE, DUEL, ENCOUNTER, FORMATION, FURNITURE, GUIDANCE, GUNNER, HANDLING, LOADOUT, PART,
    PATH, PILOT, SHOT, VEHICLE, schemas,
};
use vehicle_api::{PartRules, VehicleCatalog, VehicleModels};
use vfs::Game;

/// The kinds of records that kjk Studio's vehicle editor lists, in this order, with the heading of
/// each kind.
pub const KINDS: [(&str, &str); 16] = [
    (VEHICLE, "Vehicles"),
    ("loadout", "Sets of parts"),
    ("part", "Parts"),
    ("object", "Objects in space"),
    ("handling", "Handling"),
    ("mount", "Creatures to ride"),
    ("shot", "Shots"),
    ("damage_type", "Damage"),
    ("guidance", "Guidance of missiles"),
    ("pilot", "Pilots"),
    ("gunner", "Gunners"),
    ("formation", "Formations"),
    ("encounter", "Ship fights"),
    ("duel", "Fights that nobody sees"),
    ("path", "Paths"),
    ("furniture", "Furniture of ships"),
];

/// A mod folder with its records of new content.
pub struct ContentMod {
    folder: PathBuf,
    pub manifest: ModManifest,
    /// The records of kjk and of the other mods, which the ones of this mod change.
    base: ContentRecords,
    models: VehicleModels,
    files: Vec<RecordFile>,
    undo: Vec<Before>,
    redo: Vec<Before>,
    /// Whether the next change belongs to the same step of undo.
    in_step: bool,
    pub checked: Checked,
}

struct RecordFile {
    /// Its path in the mod, such as `records/ship.rec.toml`.
    name: String,
    doc: DocumentMut,
    /// The text on the disk.
    saved: String,
}

/// A file before a change.
struct Before {
    file: usize,
    doc: DocumentMut,
}

/// A record in one of the files of the mod.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub id: String,
    /// The kind of the record, such as `vehicle`.
    pub kind: String,
    file: usize,
    /// Its place among the `[[records]]` of the file.
    nth: usize,
}

/// What the check of the records says.
#[derive(Default)]
pub struct Checked {
    /// The fields of every record that the mod has a part of, with the fields that
    /// come from kjk and from other mods.
    pub fields: BTreeMap<String, Json>,
    pub problems: Vec<RecordProblem>,
    /// What works and is probably not wanted.
    pub warnings: Vec<String>,
    /// The vehicles, when nothing is wrong.
    pub vehicles: Option<VehicleCatalog>,
    /// All records, those of kjk too, with the changes of the mod.
    records: ContentRecords,
}

impl Checked {
    /// The ids of all records of `kind`, those of kjk too.
    pub fn ids_of(&self, kind: &str) -> Vec<String> {
        let found = self.records.of_kind(kind);
        found.map(|(id, _)| id.to_string()).collect()
    }

    /// The fields of any record.
    pub fn fields_of(&self, id: &str) -> Option<Json> {
        let id = RecordId::parse(id).ok()?;
        self.records.get(&id)?.json().ok()
    }
}

/// The steps of a path: `hull[2].half` is `hull`, `2` and `half`.
fn steps(path: &str) -> Vec<&str> {
    path.split(['.', '['])
        .map(|step| step.trim_end_matches(']'))
        .filter(|step| !step.is_empty())
        .collect()
}

/// The path of the field `name` in the table or the list at `path`.
pub fn inside(path: &str, name: &str) -> String {
    if name.bytes().all(|byte| byte.is_ascii_digit()) {
        format!("{path}[{name}]")
    } else {
        join(path, name)
    }
}

/// The value at `path` in a record.
pub fn at<'a>(fields: &'a Json, path: &str) -> Option<&'a Json> {
    steps(path).into_iter().try_fold(fields, step_into)
}

fn step_into<'a>(value: &'a Json, step: &str) -> Option<&'a Json> {
    match value {
        Json::Array(list) => list.get(step.parse::<usize>().ok()?),
        Json::Object(table) => table.get(step),
        _ => None,
    }
}

/// The shape of the records of `kind`, when it is one that this editor knows.
pub fn shape_of(kind: &str) -> Option<Shape> {
    (schemas().into_iter()).find_map(|(known, shape)| (known == kind).then_some(shape))
}

/// What a new field of this shape starts with. A table gets the fields that it has to
/// have.
pub fn first_value(shape: &Shape) -> Json {
    match shape {
        Shape::Flag => Json::from(true),
        Shape::Whole(least, most) => Json::from(0.clamp(*least, *most)),
        Shape::Number => Json::from(0.0),
        Shape::Text => Json::from(""),
        Shape::Choice(words) => Json::from(words.first().copied().unwrap_or("")),
        Shape::List(_) => Json::Array(Vec::new()),
        Shape::Fixed(item, count) => Json::Array(vec![first_value(item); *count]),
        Shape::Named(_) | Shape::Open => Json::Object(Default::default()),
        Shape::Fields { fields, .. } => {
            let needed = fields.iter().filter(|field| field.required);
            Json::Object(
                needed
                    .map(|field| (field.name.to_string(), first_value(&field.shape)))
                    .collect(),
            )
        }
        Shape::Either(first, _) => first_value(first),
    }
}

/// The shape of the field or item `step` in a table or list of this shape.
fn shape_below<'a>(shape: &'a Shape, step: &str) -> Option<&'a Shape> {
    match shape {
        Shape::Named(item) => Some(item),
        Shape::List(item) | Shape::Fixed(item, _) => Some(item),
        Shape::Fields { fields, .. } => (fields.iter())
            .find(|field| field.name == step)
            .map(|field| &field.shape),
        Shape::Either(first, second) => {
            shape_below(first, step).or_else(|| shape_below(second, step))
        }
        _ => None,
    }
}

/// The fields of a new table in the order in which a file has them. That is the order
/// of the docs, or the `order` of seats and hardpoints.
fn in_order<'a>(
    table: impl IntoIterator<Item = (&'a String, &'a Json)>,
    shape: Option<&Shape>,
) -> Vec<(&'a String, &'a Json)> {
    let mut all: Vec<_> = table.into_iter().collect();
    let place = |name: &str, value: &Json| -> i64 {
        match shape {
            Some(Shape::Fields { fields, .. }) => (fields.iter())
                .position(|field| field.name == name)
                .map_or(i64::MAX, |place| place as i64),
            _ => value.get("order").and_then(Json::as_i64).unwrap_or(0),
        }
    };
    all.sort_by_key(|(name, value)| place(name, value));
    all
}

/// `value` as TOML. A whole number stays one only when the old value was one too, or
/// when the field has no other form.
fn toml_of(value: &Json, old: Option<&Value>, shape: Option<&Shape>) -> Value {
    let whole = old.is_none_or(Value::is_integer);
    match value {
        Json::Null => Value::from(""),
        Json::Bool(flag) => Value::from(*flag),
        Json::Number(number) => match (number.as_i64(), number.as_f64()) {
            (Some(number), _) if whole => Value::from(number),
            (_, Some(number)) if old.is_some_and(Value::is_integer) && number.fract() == 0.0 => {
                Value::from(number as i64)
            }
            (_, number) => Value::from(number.unwrap_or(0.0)),
        },
        Json::String(text) => Value::from(text.as_str()),
        Json::Array(list) => {
            let old = old.and_then(Value::as_array);
            let of_tables = list.iter().any(Json::is_object);
            let mut array = Array::new();
            for (nth, item) in list.iter().enumerate() {
                let shape = shape.and_then(|shape| shape_below(shape, "0"));
                let item = toml_of(item, old.and_then(|old| old.get(nth)), shape);
                if of_tables {
                    // One table in each line can be read.
                    array.push_formatted(item.decorated("\n    ", ""));
                } else {
                    array.push(item);
                }
            }
            if of_tables {
                array.set_trailing_comma(true);
                array.set_trailing("\n");
            }
            Value::from(array)
        }
        Json::Object(table) => {
            let old = old.and_then(Value::as_inline_table);
            let mut inline = InlineTable::new();
            for (name, item) in in_order(table, shape) {
                let shape = shape.and_then(|shape| shape_below(shape, name));
                let old = old.and_then(|old| old.get(name));
                inline.insert(name, toml_of(item, old, shape));
            }
            Value::from(inline)
        }
    }
}

/// How many fields a table can have in one line of the file.
const IN_ONE_LINE: usize = 3;

/// `value` as something that a table of the file can have. A table becomes one with a
/// heading of its own.
fn item_of(value: &Json, shape: Option<&Shape>) -> Item {
    let Json::Object(fields) = value else {
        return Item::Value(toml_of(value, None, shape));
    };
    let mut table = Table::new();
    // Tables that only have other tables in them need no heading.
    table.set_implicit(!fields.is_empty() && fields.values().all(Json::is_object));
    for (name, value) in in_order(fields, shape) {
        let shape = shape.and_then(|shape| shape_below(shape, name));
        let is_large = value.as_object().is_some_and(|inside| {
            inside.len() > IN_ONE_LINE || inside.values().any(Json::is_object)
        });
        let item = if is_large {
            item_of(value, shape)
        } else {
            Item::Value(toml_of(value, None, shape))
        };
        table.insert(name, item);
    }
    Item::Table(table)
}

/// The text in front of an item of a list, in two parts. The first is the rest of the
/// line of the item before it, such as a comment behind that item. The second starts
/// with the end of that line.
fn split_line(text: &str) -> (&str, &str) {
    text.split_at(text.find('\n').unwrap_or(text.len()))
}

/// The text in front of the item `nth` of a list, or behind the last item.
fn text_before(list: &Array, nth: usize) -> String {
    let text = match list.get(nth) {
        Some(item) => item.decor().prefix(),
        None => Some(list.trailing()),
    };
    text.and_then(|text| text.as_str())
        .unwrap_or("")
        .to_string()
}

/// Moves what stands behind the last item of a list behind a comma, so that every
/// comment behind an item has the same place.
fn end_with_comma(list: &mut Array) {
    let behind = (list.iter_mut().last()).and_then(|last| {
        let behind = last.decor().suffix()?.as_str()?.to_string();
        last.decor_mut().set_suffix("");
        Some(behind)
    });
    let text = behind.unwrap_or_else(String::new) + &text_before(list, list.len());
    list.set_trailing_comma(!list.is_empty() && text.contains('\n'));
    list.set_trailing(text);
}

/// Adds `new` to the end of a list. The comment behind the item before it stays there.
fn add_to_list(list: &mut Array, new: Value) {
    let is_table = new.is_inline_table();
    let Some(last) = list.len().checked_sub(1) else {
        if is_table {
            list.push_formatted(new.decorated("\n    ", ""));
            list.set_trailing_comma(true);
            list.set_trailing("\n");
        } else {
            list.push(new);
        }
        return;
    };
    end_with_comma(list);
    let before_last = text_before(list, last);
    let behind = text_before(list, last + 1);
    let indent = before_last.rfind('\n').map(|at| &before_last[at..]);
    match (indent, behind.rfind('\n')) {
        (Some(indent), end) => {
            // What stands behind the last item is a comment to it, or lines of its own.
            let (kept, end) = behind.split_at(end.unwrap_or(behind.len()));
            list.push_formatted(new.decorated(format!("{kept}{indent}"), ""));
            list.set_trailing_comma(true);
            list.set_trailing(if end.is_empty() { "\n" } else { end });
        }
        (None, _) => list.push_formatted(new.decorated(" ", "")),
    }
}

/// Takes the item `nth` away, with the comments that belong to it.
fn take_from_list(list: &mut Array, nth: usize) {
    if nth >= list.len() {
        return;
    }
    end_with_comma(list);
    let own = text_before(list, nth);
    let next = text_before(list, nth + 1);
    let text = if next.contains('\n') {
        format!("{}{}", split_line(&own).0, split_line(&next).1)
    } else if nth + 1 < list.len() {
        own
    } else {
        next
    };
    list.remove(nth);
    match list.get_mut(nth) {
        Some(item) => item.decor_mut().set_prefix(text),
        None => list.set_trailing(text),
    }
    if list.is_empty() {
        list.set_trailing_comma(false);
        if list
            .trailing()
            .as_str()
            .is_some_and(|text| text.trim().is_empty())
        {
            list.set_trailing("");
        }
    }
}

/// A place in a file that can have more places in it.
enum Spot<'a> {
    Table(&'a mut Table),
    Value(&'a mut Value),
}

/// The name of the field `step` as the file writes it. Capital letters do not matter.
fn key_of<'a>(mut keys: impl Iterator<Item = &'a str>, step: &str) -> Option<String> {
    keys.find(|key| key.eq_ignore_ascii_case(step))
        .map(str::to_string)
}

impl<'a> Spot<'a> {
    fn of(item: &'a mut Item) -> Option<Self> {
        match item {
            Item::Table(table) => Some(Self::Table(table)),
            Item::Value(value) => Some(Self::Value(value)),
            Item::None | Item::ArrayOfTables(_) => None,
        }
    }

    /// The spot that `step` names. A table that is missing is made.
    fn enter(self, step: &str) -> Option<Self> {
        match self {
            Self::Table(table) => {
                let key = key_of(table.iter().map(|(key, _)| key), step)
                    .unwrap_or_else(|| step.to_string());
                let item = table.entry(&key).or_insert_with(|| {
                    let mut group = Table::new();
                    group.set_implicit(true);
                    Item::Table(group)
                });
                Self::of(item)
            }
            Self::Value(Value::InlineTable(table)) => {
                let key = key_of(table.iter().map(|(key, _)| key), step)
                    .unwrap_or_else(|| step.to_string());
                Some(Self::Value(
                    table.get_or_insert(&key, Value::from(InlineTable::new())),
                ))
            }
            Self::Value(Value::Array(list)) => {
                list.get_mut(step.parse::<usize>().ok()?).map(Self::Value)
            }
            Self::Value(_) => None,
        }
    }

    /// Whether there is something with the name `step` here.
    fn holds(&self, step: &str) -> bool {
        match self {
            Self::Table(table) => key_of(table.iter().map(|(key, _)| key), step).is_some(),
            Self::Value(Value::InlineTable(table)) => {
                key_of(table.iter().map(|(key, _)| key), step).is_some()
            }
            Self::Value(Value::Array(list)) => {
                step.parse::<usize>().is_ok_and(|nth| nth < list.len())
            }
            Self::Value(_) => false,
        }
    }

    /// Whether the file has a whole list with the name `step` here, and not only a
    /// change of one.
    fn has_list(&self, step: &str) -> bool {
        match self {
            Self::Table(table) => {
                let key = key_of(table.iter().map(|(key, _)| key), step);
                key.is_some_and(|key| table[&key].is_array())
            }
            Self::Value(Value::InlineTable(table)) => {
                let key = key_of(table.iter().map(|(key, _)| key), step);
                (key.and_then(|key| table.get(&key))).is_some_and(Value::is_array)
            }
            Self::Value(Value::Array(list)) => {
                (step.parse().ok().and_then(|nth| list.get(nth))).is_some_and(Value::is_array)
            }
            Self::Value(_) => false,
        }
    }

    /// The same spot after `value` was put into it.
    fn with(self, step: &str, value: &Json, shape: Option<&Shape>) -> Self {
        match self {
            Self::Table(table) => {
                Spot::Table(&mut *table).put(step, value, shape);
                Self::Table(table)
            }
            Self::Value(held) => {
                Spot::Value(&mut *held).put(step, value, shape);
                Self::Value(held)
            }
        }
    }

    /// Puts `value`, which has this shape, under the name `step`. What the file has
    /// around the old value stays, such as a comment behind it.
    fn put(self, step: &str, value: &Json, shape: Option<&Shape>) -> bool {
        match self {
            Self::Table(table) => {
                let key = key_of(table.iter().map(|(key, _)| key), step);
                match key.and_then(|key| table.get_mut(&key)) {
                    Some(Item::Value(old)) => replace(old, value, shape),
                    Some(other) => *other = item_of(value, shape),
                    None => {
                        table.insert(step, item_of(value, shape));
                    }
                }
                true
            }
            Self::Value(Value::InlineTable(table)) => {
                let key = key_of(table.iter().map(|(key, _)| key), step);
                match key.and_then(|key| table.get_mut(&key)) {
                    Some(old) => replace(old, value, shape),
                    None => {
                        table.insert(step, toml_of(value, None, shape));
                    }
                }
                true
            }
            Self::Value(Value::Array(list)) => {
                let Ok(nth) = step.parse::<usize>() else {
                    return false;
                };
                match list.get_mut(nth) {
                    Some(old) => replace(old, value, shape),
                    None => add_to_list(list, toml_of(value, None, shape)),
                }
                true
            }
            Self::Value(_) => false,
        }
    }

    fn take(self, step: &str) {
        match self {
            Self::Table(table) => {
                if let Some(key) = key_of(table.iter().map(|(key, _)| key), step) {
                    table.remove(&key);
                }
            }
            Self::Value(Value::InlineTable(table)) => {
                if let Some(key) = key_of(table.iter().map(|(key, _)| key), step) {
                    table.remove(&key);
                }
            }
            Self::Value(Value::Array(list)) => {
                if let Ok(nth) = step.parse() {
                    take_from_list(list, nth);
                }
            }
            Self::Value(_) => {}
        }
    }

    /// Gives what is called `step` the name `name`.
    fn rename(self, step: &str, name: &str) -> bool {
        match self {
            Self::Table(table) => {
                let key = key_of(table.iter().map(|(key, _)| key), step);
                let Some(item) = key.and_then(|key| table.remove(&key)) else {
                    return false;
                };
                table.insert(name, item);
                true
            }
            Self::Value(Value::InlineTable(table)) => {
                let key = key_of(table.iter().map(|(key, _)| key), step);
                let Some(value) = key.and_then(|key| table.remove(&key)) else {
                    return false;
                };
                table.insert(name, value);
                true
            }
            Self::Value(_) => false,
        }
    }
}

fn replace(old: &mut Value, value: &Json, shape: Option<&Shape>) {
    let mut new = toml_of(value, Some(old), shape);
    *new.decor_mut() = old.decor().clone();
    *old = new;
}

/// The table of a record in its file.
fn record_of(doc: &mut DocumentMut, nth: usize) -> Option<&mut Table> {
    if doc.contains_array_of_tables("records") {
        let records = doc.get_mut("records")?.as_array_of_tables_mut()?;
        return records.get_mut(nth);
    }
    (nth == 0).then(|| doc.as_table_mut())
}

impl ContentMod {
    /// Reads the mod in `folder` like [`Self::open`]. Its records can use everything that the
    /// crates of `engine` bring to the game that the mod is for, such as the Ebon Hawk.
    pub fn open_in(
        engine: &Engine,
        folder: &Path,
        others: &[PathBuf],
        models: VehicleModels,
    ) -> Result<Self, String> {
        let game = ModSource::open(folder)?.manifest()?.game;
        let base = content_catalog::records_of(engine, game)?;
        Self::open(folder, others, (base, models))
    }

    /// Reads the mod in `folder`. Its records can use those of the program, which are in
    /// `base`, and those of the mods in `others`, and change them. `models` are the ways to
    /// drive and to fly that they can name.
    pub fn open(
        folder: &Path,
        others: &[PathBuf],
        (mut base, models): (ContentRecords, VehicleModels),
    ) -> Result<Self, String> {
        let source = ModSource::open(folder)?;
        let manifest = source.manifest()?;
        for other in others {
            let source = ModSource::open(other)?;
            let id = source.manifest()?.id;
            let patches = patches_in(&mod_record_files_in(&source)?)?;
            base = base
                .with(&[(id.clone(), patches)])?
                .with_files(mod_files_in(&source, &id)?);
        }
        let base = base.with_files(mod_files_in(&source, &manifest.id)?);
        let mut files = Vec::new();
        for (name, text) in mod_record_files_in(&source)? {
            // The check says what is wrong with the file in the words of the game.
            parse_record_toml(&text, &name)?;
            let doc = (text.parse()).map_err(|error| format!("{name}: {error}"))?;
            files.push(RecordFile {
                name,
                doc,
                saved: text,
            });
        }
        let mut opened = Self {
            folder: folder.to_path_buf(),
            manifest,
            base,
            models,
            files,
            undo: Vec::new(),
            redo: Vec::new(),
            in_step: false,
            checked: Checked::default(),
        };
        opened.check();
        Ok(opened)
    }

    pub fn folder(&self) -> &Path {
        &self.folder
    }

    pub fn game(&self) -> Game {
        self.manifest.game
    }

    /// The records of new content that the mod has, in the order of the files.
    pub fn entries(&self) -> Vec<Entry> {
        let mut found = Vec::new();
        for (file, held) in self.files.iter().enumerate() {
            let records = held.doc.get("records").and_then(Item::as_array_of_tables);
            let tables: Vec<&Table> = match records {
                Some(records) => records.iter().collect(),
                None => vec![held.doc.as_table()],
            };
            for (nth, table) in tables.into_iter().enumerate() {
                let id = table.get("record").and_then(Item::as_str);
                let id = id.and_then(|id| RecordId::parse(id).ok());
                let is_gone = table.get("deleted").and_then(Item::as_bool) == Some(true);
                if let Some(id) = id.filter(|_| !is_gone)
                    && let Some(kind) = id.content_kind()
                {
                    found.push(Entry {
                        id: id.to_string(),
                        kind: kind.to_string(),
                        file,
                        nth,
                    });
                }
            }
        }
        found
    }

    /// The name of the file that `entry` is in.
    pub fn file_of(&self, entry: &Entry) -> &str {
        &self.files[entry.file].name
    }

    /// The value at `path` of a record, with what comes from kjk and from other mods.
    pub fn get(&self, entry: &Entry, path: &str) -> Option<&Json> {
        at(self.checked.fields.get(&entry.id)?, path)
    }

    /// What the record can have. The numbers of a handling record and of a pilot depend
    /// on its model.
    pub fn shape(&self, entry: &Entry) -> Option<Shape> {
        let model = self.get(entry, "model").and_then(Json::as_str);
        let keys = match entry.kind.as_str() {
            HANDLING => model.and_then(|model| Some(self.models.handling.get(model)?.keys())),
            PILOT => model.and_then(|model| Some(self.models.pilots.get(model)?.keys())),
            kind => return shape_of(kind),
        };
        let model = FieldShape {
            name: "model",
            summary: "The code that moves the vehicle. The other fields are its numbers.",
            shape: Shape::Text,
            required: true,
        };
        let keys = keys.unwrap_or(&[]).iter().map(|key| FieldShape {
            name: key.name,
            summary: key.summary,
            shape: if key.words.is_empty() {
                Shape::Number
            } else {
                Shape::Choice(key.words)
            },
            required: key.default.is_none(),
        });
        let mut fields: Vec<FieldShape> = std::iter::once(model).chain(keys).collect();
        if entry.kind == PILOT {
            let of_mods = [
                (
                    "planner",
                    "The function of a mod that says what the pilot does next.",
                ),
                (
                    "choices",
                    "The function of a mod that decides whether the pilot fights on, flees, gives up its cargo, surrenders or calls for help.",
                ),
            ];
            fields.extend(of_mods.map(|(name, summary)| FieldShape {
                name,
                summary,
                shape: Shape::Text,
                required: false,
            }));
        }
        Some(Shape::Fields {
            summary: "",
            fields,
        })
    }

    /// What the text at `path` of a record can be, such as the ids of the parts that
    /// fit a hardpoint. There is nothing for a text that names no record.
    pub fn choices(&self, entry: &Entry, path: &str) -> Vec<String> {
        let ids = |kind| self.checked.ids_of(kind);
        let steps = steps(path);
        match (entry.kind.as_str(), steps.as_slice()) {
            (VEHICLE, ["tuning", _]) => ids(HANDLING),
            (VEHICLE, ["path"]) => ids(PATH),
            (VEHICLE, ["loadout", hardpoint]) => self.fitting(&entry.id, hardpoint),
            (VEHICLE, ["autopilot"]) => ids(PILOT),
            (VEHICLE, ["seats", _, "crew"]) => ids(GUNNER),
            (GUNNER, ["policy"]) => self.models.policies.ids().map(str::to_string).collect(),
            (ENCOUNTER, ["ship", "ship"] | ["groups", _, "ship"]) => {
                [ids(VEHICLE), ids(LOADOUT)].concat()
            }
            (ENCOUNTER, ["ship", "seat"]) => {
                let ship = self.get(entry, "ship.ship").and_then(Json::as_str);
                self.seats_of(ship.unwrap_or(""))
            }
            (ENCOUNTER, ["groups", _, "pilot"]) => ids(PILOT),
            (ENCOUNTER, ["groups", own, "attacks"]) => {
                let groups = self.get(entry, "groups").and_then(Json::as_object);
                let names = groups.into_iter().flat_map(|groups| groups.keys());
                names.filter(|name| name != own).cloned().collect()
            }
            (DUEL, ["ship" | "target"]) => ids(VEHICLE),
            (DUEL, ["pilot"]) => ids(PILOT),
            (ENCOUNTER, ["groups", _, "formation"]) => ids(FORMATION),
            (VEHICLE, ["inside", "furniture", _, "kind"]) => ids(FURNITURE),
            (LOADOUT, ["vehicle"]) => ids(VEHICLE),
            (LOADOUT, ["parts", hardpoint]) => {
                let vehicle = self.get(entry, "vehicle").and_then(Json::as_str);
                self.fitting(vehicle.unwrap_or(""), hardpoint)
            }
            (PART, ["gun", "shot"]) => ids(SHOT),
            (SHOT, ["damage_type"]) => ids(DAMAGE_TYPE),
            (SHOT, ["guidance"]) => ids(GUIDANCE),
            (HANDLING, ["model"]) => self.models.handling.ids().map(str::to_string).collect(),
            (PILOT, ["model"]) => self.models.pilots.ids().map(str::to_string).collect(),
            (PILOT, ["planner"]) => self.models.planners.keys().cloned().collect(),
            (PILOT, ["choices"]) => self.models.choices.keys().cloned().collect(),
            (GUIDANCE, ["guide"]) => self.models.guides.keys().cloned().collect(),
            (PART, ["hook"]) => self.models.part_hooks.keys().cloned().collect(),
            _ => Vec::new(),
        }
    }

    /// The names of the seats of `ship`, which is a vehicle or a set of parts for one.
    fn seats_of(&self, ship: &str) -> Vec<String> {
        let fields = self.checked.fields_of(ship);
        let vehicle = (fields.as_ref())
            .and_then(|fields| fields.get("vehicle")?.as_str())
            .and_then(|vehicle| self.checked.fields_of(vehicle));
        let seats = (vehicle.or(fields)).and_then(|fields| fields.get("seats").cloned());
        seats
            .as_ref()
            .and_then(Json::as_object)
            .map_or_else(Vec::new, |seats| seats.keys().cloned().collect())
    }

    /// The parts that fit a hardpoint of `vehicle`.
    fn fitting(&self, vehicle: &str, hardpoint: &str) -> Vec<String> {
        let fields = self.checked.fields_of(vehicle);
        let hardpoint = fields
            .as_ref()
            .and_then(|fields| at(fields, &join("hardpoints", hardpoint)));
        let Some(hardpoint) = hardpoint else {
            return Vec::new();
        };
        let size = |record: &Json| record.get("size").and_then(Json::as_u64).unwrap_or(1);
        let kinds = hardpoint.get("kinds").and_then(Json::as_array);
        let mut parts = self.checked.ids_of(PART);
        parts.retain(|part| {
            self.checked.fields_of(part).is_some_and(|part| {
                let kind = part.get("kind");
                size(&part) <= size(hardpoint)
                    && kinds.is_some_and(|kinds| kinds.iter().any(|fits| Some(fits) == kind))
            })
        });
        parts
    }

    /// The next change can be taken back alone.
    pub fn end_step(&mut self) {
        self.in_step = false;
    }

    fn remember(&mut self, file: usize) {
        let is_known = self.in_step && self.undo.last().is_some_and(|last| last.file == file);
        if !is_known {
            let doc = self.files[file].doc.clone();
            self.undo.push(Before { file, doc });
        }
        self.redo.clear();
        self.in_step = true;
    }

    fn spot<'a>(files: &'a mut [RecordFile], entry: &Entry) -> Option<Spot<'a>> {
        let record = record_of(&mut files[entry.file].doc, entry.nth)?;
        Spot::Table(record).enter("fields")
    }

    /// Sets the field at `path` to `value`. A place after the last one of a list adds
    /// to the list.
    pub fn set(&mut self, entry: &Entry, path: &str, value: &Json) -> Result<(), String> {
        self.change(entry, path, value, |spot, last, value, shape| {
            spot.put(last, value, shape)
        })?;
        self.check();
        Ok(())
    }

    /// Does `change` at `path`. A list is one value for the game, so a list that comes
    /// from somewhere else is first copied into the file.
    fn change(
        &mut self,
        entry: &Entry,
        path: &str,
        value: &Json,
        change: impl FnOnce(Spot<'_>, &str, &Json, Option<&Shape>) -> bool,
    ) -> Result<(), String> {
        let steps = steps(path);
        let Some((last, way)) = steps.split_last() else {
            return Err("a field has to have a name".into());
        };
        let refused = || format!("{}: the file has no place for `{path}`", entry.id);
        self.remember(entry.file);
        let fields = self.checked.fields.get(&entry.id);
        let mut spot = Self::spot(&mut self.files, entry).ok_or_else(refused)?;
        let mut above = fields;
        let whole = shape_of(&entry.kind);
        let mut shape = whole.as_ref();
        for step in way {
            above = above.and_then(|value| step_into(value, step));
            shape = shape.and_then(|shape| shape_below(shape, step));
            if let Some(list @ Json::Array(_)) = above
                && !spot.has_list(step)
            {
                spot = spot.with(step, list, shape);
            }
            spot = spot.enter(step).ok_or_else(refused)?;
        }
        let shape = shape.and_then(|shape| shape_below(shape, last));
        if change(spot, last, value, shape) {
            Ok(())
        } else {
            Err(refused())
        }
    }

    /// Takes away what is at `path`. A field that kjk or another mod has is taken away
    /// with `{ clear = true }`.
    pub fn remove(&mut self, entry: &Entry, path: &str) -> Result<(), String> {
        self.change(entry, path, &Json::Null, |spot, last, _, _| {
            spot.take(last);
            true
        })?;
        let is_in_list = path.ends_with(']');
        let id = RecordId::parse(&entry.id)?;
        let base = self.base.get(&id).and_then(|record| record.json().ok());
        if !is_in_list && base.is_some_and(|base| at(&base, path).is_some()) {
            let clear = Json::Object(
                [("clear".to_string(), Json::from(true))]
                    .into_iter()
                    .collect(),
            );
            self.change(entry, path, &clear, |spot, last, clear, _| match spot {
                Spot::Table(table) => {
                    table.insert(last, Item::Value(toml_of(clear, None, None)));
                    true
                }
                spot => spot.put(last, clear, None),
            })?;
        }
        self.check();
        Ok(())
    }

    /// Gives the table at `path` another name. The parts of a hardpoint go along.
    pub fn rename(&mut self, entry: &Entry, path: &str, name: &str) -> Result<(), String> {
        let (parent, old) = path.rsplit_once('.').unwrap_or(("", path));
        if name == old {
            return Ok(());
        }
        let is_plain = |byte: u8| matches!(byte, b'a'..=b'z' | b'0'..=b'9' | b'_' | b'-');
        if name.is_empty() || !name.bytes().all(is_plain) {
            return Err(format!(
                "`{name}` is no name. A name has small letters, digits, `_` and `-`"
            ));
        }
        if self.get(entry, &join(parent, name)).is_some() {
            return Err(format!("there is a `{name}` already"));
        }
        let renamed = self.change(entry, path, &Json::Null, |spot, last, _, _| {
            spot.holds(last) && spot.rename(last, name)
        });
        renamed.map_err(|_| {
            format!("`{path}` comes from the record of kjk or of another mod, and keeps its name")
        })?;
        if parent == "hardpoints" {
            self.rename_part(entry, "loadout", old, name)?;
            for loadout in self.entries() {
                if loadout.kind == LOADOUT
                    && self.get(&loadout, "vehicle").and_then(Json::as_str) == Some(&entry.id)
                {
                    self.rename_part(&loadout, "parts", old, name)?;
                }
            }
        }
        self.check();
        Ok(())
    }

    fn rename_part(
        &mut self,
        entry: &Entry,
        list: &str,
        old: &str,
        name: &str,
    ) -> Result<(), String> {
        if self.get(entry, &join(list, old)).is_none() {
            return Ok(());
        }
        let in_step = self.in_step;
        let part = join(list, old);
        self.change(entry, &part, &Json::Null, |spot, last, _, _| {
            !spot.holds(last) || spot.rename(last, name)
        })?;
        self.in_step = in_step;
        Ok(())
    }

    /// Puts a new record into a file of its own. It gets the fields of the record
    /// `like`, or only those that it has to have.
    pub fn create(&mut self, kind: &str, name: &str, like: Option<&str>) -> Result<Entry, String> {
        let shape = shape_of(kind).ok_or_else(|| format!("there is no kind `{kind}`"))?;
        let fields = match like {
            Some(like) => (self.checked.fields_of(like))
                .ok_or_else(|| format!("there is no record `{like}`"))?,
            None => first_value(&shape),
        };
        let id = RecordId::parse(&format!("{}:{kind}/{name}", self.manifest.id))?.to_string();
        if self.checked.ids_of(kind).contains(&id) {
            return Err(format!("there is a record `{id}` already"));
        }
        let file = format!("records/{name}_{kind}.rec.toml");
        if self.files.iter().any(|held| held.name == file) || self.folder.join(&file).exists() {
            return Err(format!("there is a file {file} already"));
        }
        let mut doc = DocumentMut::new();
        doc.insert("schema", Item::Value(Value::from(RECORD_SCHEMA)));
        doc.insert("record", Item::Value(Value::from(id.as_str())));
        doc.insert("fields", item_of(&fields, Some(&shape)));
        if like.is_none()
            && let Some(shown) = doc["fields"].get_mut("name")
        {
            *shown = Item::Value(Value::from(name));
        }
        self.files.push(RecordFile {
            name: file,
            doc,
            saved: String::new(),
        });
        // The steps of undo name the files by their places, which stay as they are.
        self.end_step();
        self.check();
        let entries = self.entries();
        (entries.into_iter().find(|entry| entry.id == id)).ok_or_else(|| format!("{id} is missing"))
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn undo(&mut self) {
        let Some(before) = self.undo.pop() else {
            return;
        };
        let after = self.swap(before);
        self.redo.push(after);
    }

    pub fn redo(&mut self) {
        let Some(after) = self.redo.pop() else {
            return;
        };
        let before = self.swap(after);
        self.undo.push(before);
    }

    fn swap(&mut self, other: Before) -> Before {
        let now = std::mem::replace(&mut self.files[other.file].doc, other.doc);
        self.in_step = false;
        self.check();
        Before {
            file: other.file,
            doc: now,
        }
    }

    /// Whether a file has changes that are not on the disk.
    pub fn is_changed(&self) -> bool {
        (self.files.iter()).any(|file| file.doc.to_string() != file.saved)
    }

    /// Writes the files with changes. A file that somebody else changed since then is
    /// not written, and the message names it.
    pub fn save(&mut self) -> Result<usize, String> {
        let mut written = 0;
        for file in &mut self.files {
            let text = file.doc.to_string();
            if text == file.saved {
                continue;
            }
            let path = self.folder.join(&file.name);
            let on_disk = match std::fs::read_to_string(&path) {
                Ok(text) => text,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
                Err(error) => return Err(format!("{}: {error}", file.name)),
            };
            if on_disk != file.saved {
                return Err(format!(
                    "{} was changed by another program since it was opened. Open the mod again to get these changes",
                    file.name
                ));
            }
            store::write_atomically(&path, text.as_bytes())
                .map_err(|error| format!("{}: {error}", file.name))?;
            file.saved = text;
            written += 1;
        }
        Ok(written)
    }

    /// The text of the file that `entry` is in, as it would be saved.
    pub fn text_of(&self, entry: &Entry) -> String {
        self.files[entry.file].doc.to_string()
    }

    /// Checks all records again.
    fn check(&mut self) {
        let mut checked = Checked::default();
        match self.merged() {
            Ok(records) => {
                let own: Vec<String> = self.entries().into_iter().map(|entry| entry.id).collect();
                for (id, record) in records.iter() {
                    let id = id.to_string();
                    if own.contains(&id)
                        && let Ok(fields) = record.json()
                    {
                        checked.fields.insert(id, fields);
                    }
                }
                match content_catalog::vehicles(&records, &self.models) {
                    Ok(vehicles) => {
                        checked.warnings = vehicles.warnings(|id| own.iter().any(|own| own == id));
                        checked.vehicles = Some(vehicles);
                    }
                    Err(problems) => checked.problems = problems,
                }
                if let Err(problems) = faction_builtin::catalog(&records) {
                    checked.problems.extend(problems);
                }
                if let Err(problems) = record::animations(&records) {
                    checked.problems.extend(problems);
                }
                checked.records = records;
            }
            Err(says) => {
                // The fields of before stay, so that the window has something to show.
                checked.fields = std::mem::take(&mut self.checked.fields);
                checked.records = std::mem::take(&mut self.checked.records);
                checked.problems.push(RecordProblem {
                    mod_id: self.manifest.id.clone(),
                    file: String::new(),
                    line: None,
                    error: CatalogError {
                        record: String::new(),
                        field: FieldError::new("", says),
                    },
                });
            }
        }
        self.checked = checked;
    }

    fn merged(&self) -> Result<ContentRecords, String> {
        let files = self.files.iter();
        let texts: Vec<(String, String)> = files
            .map(|file| (file.name.clone(), file.doc.to_string()))
            .collect();
        let patches = patches_in(&texts)?;
        self.base
            .clone()
            .with(&[(self.manifest.id.clone(), patches)])
    }

    /// The numbers of a vehicle or of a set of parts that somebody who builds it wants
    /// to see, each with its name. There are none while something is wrong.
    pub fn numbers(&self, entry: &Entry) -> Vec<(String, String)> {
        let Some(vehicles) = &self.checked.vehicles else {
            return Vec::new();
        };
        let id = InternId::of(&entry.id);
        let Some((vehicle, parts)) = vehicles.named(id) else {
            return Vec::new();
        };
        let mut found = Vec::new();
        let mut say = |name: &str, says: String| found.push((name.to_string(), says));
        let media = [
            (Medium::Air, "In the air"),
            (Medium::Vacuum, "In space"),
            (Medium::Water, "Under water"),
        ];
        let new_craft = |medium: Medium| {
            vehicles.craft_with(
                (vehicle, parts),
                RigidState::default(),
                medium,
                PartInstanceId::default,
            )
        };
        let mut is_first = true;
        for (medium, name) in media {
            if vehicle.tuning(medium) == InternId::NONE {
                continue;
            }
            let craft = new_craft(medium);
            let Some(stats) = craft.stats else {
                continue;
            };
            if std::mem::take(&mut is_first) {
                let limit = vehicle.record.max_mass_kg;
                let most = limit.map_or_else(String::new, |most| format!(" of {most:.0} kg"));
                say("Mass with parts", format!("{:.0} kg{most}", stats.mass_kg));
            }
            say(
                name,
                format!(
                    "{:.0} m/s, {:.0} m/s with boost, {:.1} m/s² forward",
                    stats.top_speed, stats.boost_speed, stats.thrust[0]
                ),
            );
        }
        let Some(systems) = new_craft(Medium::Vacuum).systems else {
            return found;
        };
        say("Hull", format!("{} points", systems.hull));
        let shield = systems.shields[..vehicle.sides()].first().copied();
        if let Some(points) = shield.filter(|points| *points > 0) {
            let sides = vehicle.sides();
            say(
                "Shields",
                format!("{points} points on each of {sides} sides"),
            );
        }
        let supply = vehicles.supply(&systems, &PartRules::default());
        if let Some(output) = supply.output {
            let used: u32 = supply.draw.iter().sum();
            say("Power", format!("the parts use {used} of {output} units"));
        }
        found
    }
}

/// The records of new content in these files.
fn patches_in(files: &[(String, String)]) -> Result<Vec<RecordPatch>, String> {
    let mut patches = Vec::new();
    for (name, text) in files {
        patches.extend(parse_record_toml(text, name)?);
    }
    patches.retain(|patch| patch.record.is_content());
    Ok(patches)
}
