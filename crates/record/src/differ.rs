//! The fields that two mods set to different values (`kjk mod patch`).
//!
//! The scan of [`crate::scan_static_conflicts`] says which mod changes a field
//! after another mod. This compares what both mods set, and it writes the
//! records of a patch with the values that the player chose.

use std::collections::{BTreeMap, BTreeSet};

use toml_edit::{Array, ArrayOfTables, DocumentMut, InlineTable, Item, Table, Value};

use crate::db::{ProvenanceTracker, record_files, scalar_to_twoda_bytes};
use crate::id::RecordId;
use crate::patch::{FieldOp, FieldValue, RecordPatch, is_gff};
use crate::pkg::ModSource;

/// What a mod does with one field of a record.
#[derive(Clone, Debug, PartialEq)]
pub struct FieldChange {
    /// The field's name as the mod writes it.
    pub name: String,
    /// The new value, or `None` when the mod removes the whole record.
    pub op: Option<FieldOp>,
    /// The record file of the mod.
    pub file: String,
}

/// Every field that the records of one mod change, by its name in small
/// letters. A table in a GFF file is there as its parts, such as `stats.str`.
#[derive(Clone, Debug, Default)]
pub struct ModChanges(BTreeMap<RecordId, BTreeMap<String, FieldChange>>);

impl ModChanges {
    /// Reads the record files of a mod. The last value of a field counts.
    pub fn of(source: &ModSource) -> Result<ModChanges, String> {
        let (changes, broken) = ModChanges::readable(source);
        match broken.into_iter().next() {
            None => Ok(changes),
            Some(why) => Err(why),
        }
    }

    /// Reads the record files of a mod as [`Self::of`] does. The changes are
    /// those of the files that kjk can read, and the list says what is wrong
    /// with each of the others.
    pub fn readable(source: &ModSource) -> (ModChanges, Vec<String>) {
        let mut changes = ModChanges::default();
        let mut broken = Vec::new();
        let files = record_files(source, str::to_string).unwrap_or_else(|why| {
            broken.push(why);
            Vec::new()
        });
        for (file, patches) in files {
            match patches {
                Ok(patches) => (patches.into_iter()).for_each(|patch| changes.add(patch, &file)),
                Err(why) => broken.push(why),
            }
        }
        (changes, broken)
    }

    fn add(&mut self, patch: RecordPatch, file: &str) {
        let fields = self.0.entry(patch.record.clone()).or_default();
        let removed = ProvenanceTracker::delete_key(&patch.record);
        let change = |name: &str, op| FieldChange {
            name: name.to_string(),
            op,
            file: file.to_string(),
        };
        if patch.deleted {
            fields.clear();
            fields.insert(removed.to_string(), change(removed, None));
            return;
        }
        fields.remove(removed);
        for (name, op) in patch.smallest_fields() {
            let field = name.to_ascii_lowercase();
            // A new value of a whole field takes its parts away.
            if is_gff(&patch.record) {
                fields.retain(|part, _| !is_part(&field, part));
            }
            fields.insert(field, change(&name, Some(op)));
        }
    }

    /// What the mod does with the field `field` of `record`. The name of the
    /// field is in small letters.
    pub fn get(&self, record: &RecordId, field: &str) -> Option<&FieldChange> {
        self.0.get(record)?.get(field)
    }

    /// What the mod does with the whole record, when it removes it.
    fn removal(&self, record: &RecordId) -> Option<&FieldChange> {
        self.get(record, ProvenanceTracker::delete_key(record))
    }

    /// The change of the mod that decides what the game has in the field
    /// `field` of `record`: the change of the field itself, or else the one of
    /// the nearest field that it is a part of.
    fn deciding(&self, record: &RecordId, field: &str) -> Option<&FieldChange> {
        let own = self.get(record, field);
        if own.is_some() || !is_gff(record) {
            return own;
        }
        let (whole, _) = field.rsplit_once('.')?;
        self.deciding(record, whole)
    }

    /// Whether the mod changes the field `field` of `record`, removes the
    /// record, or changes a record that another mod removes.
    pub fn touches(&self, record: &RecordId, field: &str) -> bool {
        let any = || self.0.get(record).is_some_and(|fields| !fields.is_empty());
        self.deciding(record, field).is_some()
            || self.removal(record).is_some()
            || (field == ProvenanceTracker::delete_key(record) && any())
    }
}

/// Why a patch cannot choose between two values.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoChoice {
    /// One of the mods removes the whole record.
    Removed,
    /// One of the mods adds or removes entries of a list, and the game
    /// applies both changes.
    List,
    /// One of the mods sets a field that has a part in the other mod to a
    /// value without parts.
    Kind,
}

impl NoChoice {
    pub fn text(self) -> &'static str {
        match self {
            NoChoice::Removed => {
                "One of the two mods removes this record, and a patch cannot take back a removal."
            }
            NoChoice::List => {
                "The two mods change the entries of a list, and a patch cannot choose between such changes."
            }
            NoChoice::Kind => {
                "One of the two mods sets the whole field to one value, and the other mod sets only a part of it. A patch cannot choose between them."
            }
        }
    }
}

/// One field that two mods set to different values.
#[derive(Clone, Debug, PartialEq)]
pub struct Difference {
    pub record: RecordId,
    /// The field's name in small letters.
    pub field: String,
    /// What each of the two mods sets.
    pub sets: [FieldChange; 2],
    pub no_choice: Option<NoChoice>,
}

impl Difference {
    /// The name with which a player or an AI chooses a value of this field.
    pub fn name(&self) -> String {
        field_name(&self.record, &self.field)
    }
}

/// The name of the field `field` of `record`, such as
/// `k1:2da/baseitems/vibroblade/cost`.
pub fn field_name(record: &RecordId, field: &str) -> String {
    format!("{record}/{field}")
}

/// Whether `op` adds entries to a list or removes some.
fn changes_list(op: &FieldOp) -> bool {
    matches!(op, FieldOp::ListMut { .. })
}

/// Whether the two values are the same for the game. Two mods that only add
/// entries to a list do not differ, because the game adds all of them.
fn same(record: &RecordId, one: &FieldOp, other: &FieldOp) -> bool {
    let cell = |op: &FieldOp| match op {
        FieldOp::Clear => Some(b"****".to_vec()),
        FieldOp::Set(value) => scalar_to_twoda_bytes(value),
        FieldOp::ListMut { .. } => None,
    };
    let only_adds =
        |op: &FieldOp| matches!(op, FieldOp::ListMut { remove, .. } if remove.is_empty());
    one == other
        || match record {
            RecordId::TwoDa { .. } => cell(one).is_some() && cell(one) == cell(other),
            _ => is_gff(record) && only_adds(one) && only_adds(other),
        }
}

/// Whether `part` is a part of the field `whole`.
fn is_part(whole: &str, part: &str) -> bool {
    (part.strip_prefix(whole)).is_some_and(|rest| rest.starts_with('.'))
}

/// What two mods do with one field.
enum Both {
    Same,
    Differ(Box<Difference>),
}

/// What the mods `one` and `other` do with the field `field` of `record`, or
/// `None` when one of them does not change it. A mod that clears a whole field
/// clears each part of it too.
fn compare(one: &ModChanges, other: &ModChanges, record: &RecordId, field: &str) -> Option<Both> {
    let mut sets = [
        one.deciding(record, field)?.clone(),
        other.deciding(record, field)?.clone(),
    ];
    let ops = [sets[0].op.as_ref()?, sets[1].op.as_ref()?];
    let whole = |set: &FieldChange| !set.name.eq_ignore_ascii_case(field);
    let no_choice = if (sets.iter()).any(|set| whole(set) && set.op != Some(FieldOp::Clear)) {
        Some(NoChoice::Kind)
    } else {
        ops.into_iter().any(changes_list).then_some(NoChoice::List)
    };
    if no_choice != Some(NoChoice::Kind) && same(record, ops[0], ops[1]) {
        return Some(Both::Same);
    }
    // The patch sets only the part, with the name that a mod writes for it.
    let name = sets.iter().find(|set| !whole(set))?.name.clone();
    for set in &mut sets {
        if whole(set) {
            set.name.clone_from(&name);
        }
    }
    Some(Both::Differ(Box::new(Difference {
        record: record.clone(),
        field: field.to_string(),
        sets,
        no_choice,
    })))
}

/// The fields that both mods set and that do not get the same value from
/// both, by record and field. Each is the smallest field that a mod sets, so
/// `Stats = { Str = 18 }` and `"Stats.Str" = 20` differ in `stats.str`.
pub fn differences(one: &ModChanges, other: &ModChanges) -> Vec<Difference> {
    let mut found = Vec::new();
    for (record, fields) in &one.0 {
        let Some(others) = other.0.get(record) else {
            continue;
        };
        let removals = [one.removal(record), other.removal(record)];
        if removals.iter().any(Option::is_some) {
            let any = |fields: &BTreeMap<String, FieldChange>| fields.values().next().cloned();
            let first = removals[0].cloned().or_else(|| any(fields));
            let second = removals[1].cloned().or_else(|| any(others));
            if let ([Some(_), None] | [None, Some(_)], Some(first), Some(second)) =
                (removals, first, second)
            {
                found.push(Difference {
                    record: record.clone(),
                    field: ProvenanceTracker::delete_key(record).to_string(),
                    sets: [first, second],
                    no_choice: Some(NoChoice::Removed),
                });
            }
            continue;
        }
        let names: BTreeSet<&String> = fields.keys().chain(others.keys()).collect();
        found.extend(names.into_iter().filter_map(|field| {
            match compare(one, other, record, field)? {
                Both::Same => None,
                Both::Differ(difference) => Some(*difference),
            }
        }));
    }
    found
}

/// Whether both mods set the field `field` of `record` to the same value. The
/// name of the field is in small letters.
pub fn agree(one: &ModChanges, other: &ModChanges, record: &RecordId, field: &str) -> bool {
    matches!(compare(one, other, record, field), Some(Both::Same))
}

fn value_toml(value: &FieldValue) -> Value {
    match value {
        FieldValue::Bool(value) => (*value).into(),
        FieldValue::Int(value) => (*value).into(),
        FieldValue::Float(value) => (*value).into(),
        FieldValue::Str(value) => value.as_str().into(),
        FieldValue::RefRow { table, label } => {
            inline([("ref_row", format!("{table}:{label}").into())])
        }
        FieldValue::Array(items) => list_toml(items),
        FieldValue::Table(fields) => inline(
            fields
                .iter()
                .map(|(name, value)| (name.as_str(), value_toml(value))),
        ),
    }
}

fn list_toml(items: &[FieldValue]) -> Value {
    Value::Array(items.iter().map(value_toml).collect::<Array>())
}

fn inline<'a>(fields: impl IntoIterator<Item = (&'a str, Value)>) -> Value {
    Value::InlineTable(fields.into_iter().collect::<InlineTable>())
}

/// `op` as a record file writes it.
pub fn op_toml(op: &FieldOp) -> Value {
    match op {
        FieldOp::Clear => inline([("clear", true.into())]),
        FieldOp::Set(value) => value_toml(value),
        FieldOp::ListMut { add, remove } => {
            let lists = [("add", add), ("remove", remove)];
            let given = lists.into_iter().filter(|(_, items)| !items.is_empty());
            inline(given.map(|(name, items)| (name, list_toml(items))))
        }
    }
}

/// A record file that sets `fields`. The fields of one record come after each
/// other.
pub fn records_toml<'a>(
    fields: impl IntoIterator<Item = (&'a RecordId, &'a str, &'a FieldOp)>,
) -> String {
    let mut tables: Vec<(&RecordId, Table)> = Vec::new();
    for (record, name, op) in fields {
        if tables.last().is_none_or(|(last, _)| *last != record) {
            tables.push((record, Table::new()));
        }
        if let Some((_, table)) = tables.last_mut() {
            table.insert(name, Item::Value(op_toml(op)));
        }
    }
    let records: ArrayOfTables = (tables.into_iter())
        .map(|(record, fields)| {
            let mut table = Table::new();
            table.insert("record", toml_edit::value(record.to_string()));
            table.insert("fields", Item::Table(fields));
            table
        })
        .collect();
    let mut doc = DocumentMut::new();
    doc.insert("records", Item::ArrayOfTables(records));
    doc.to_string()
}
