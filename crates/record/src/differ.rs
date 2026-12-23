//! The fields that two mods set to different values (`kjk mod patch`).
//!
//! The scan of [`crate::scan_static_conflicts`] says which mod changes a field
//! after another mod. This compares what both mods set, and it writes the
//! records of a patch with the values that the player chose.

use std::collections::BTreeMap;

use toml_edit::{Array, ArrayOfTables, DocumentMut, InlineTable, Item, Table, Value};

use crate::db::{ProvenanceTracker, mod_record_files_in, scalar_to_twoda_bytes};
use crate::id::RecordId;
use crate::patch::{FieldOp, FieldValue, parse_record_toml};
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

/// Every field that the records of one mod change.
#[derive(Clone, Debug, Default)]
pub struct ModChanges(BTreeMap<RecordId, BTreeMap<String, FieldChange>>);

impl ModChanges {
    /// Reads the record files of a mod. The last value of a field counts.
    pub fn of(source: &ModSource) -> Result<ModChanges, String> {
        let mut changes = ModChanges::default();
        for (file, text) in mod_record_files_in(source)? {
            for patch in parse_record_toml(&text, &file)? {
                let fields = changes.0.entry(patch.record.clone()).or_default();
                let removed = ProvenanceTracker::delete_key(&patch.record);
                if patch.deleted {
                    fields.clear();
                    let change = FieldChange {
                        name: removed.to_string(),
                        op: None,
                        file: file.clone(),
                    };
                    fields.insert(removed.to_string(), change);
                    continue;
                }
                fields.remove(removed);
                for (name, op) in patch.fields {
                    let change = FieldChange {
                        name: name.clone(),
                        op: Some(op),
                        file: file.clone(),
                    };
                    fields.insert(name.to_ascii_lowercase(), change);
                }
            }
        }
        Ok(changes)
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
}

/// Why a patch cannot choose between two values.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoChoice {
    /// One of the mods removes the whole record.
    Removed,
    /// One of the mods adds or removes entries of a list, and the game
    /// applies both changes.
    List,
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
    match record {
        RecordId::TwoDa { .. } if cell(one).is_some() => cell(one) == cell(other),
        _ if changes_list(one) => is_gff(record) && only_adds(one) && only_adds(other),
        _ => one == other,
    }
}

/// Whether the fields of `record` can have parts, such as `Stats` with
/// `Stats.Str`.
fn is_gff(record: &RecordId) -> bool {
    matches!(
        record,
        RecordId::OverrideGff { .. } | RecordId::ModuleGff { .. }
    )
}

/// Whether `part` is a part of the field `whole`.
fn is_part(whole: &str, part: &str) -> bool {
    (part.strip_prefix(whole)).is_some_and(|rest| rest.starts_with('.'))
}

/// The fields that both mods set and that do not get the same value from
/// both, by record and field. When one mod sets a whole field and the other a
/// part of it, the part is the field.
pub fn differences(one: &ModChanges, other: &ModChanges) -> Vec<Difference> {
    let mut found = Vec::new();
    for (record, fields) in &one.0 {
        let Some(others) = other.0.get(record) else {
            continue;
        };
        let mut add = |field: &str, sets: [&FieldChange; 2], no_choice| {
            found.push(Difference {
                record: record.clone(),
                field: field.to_string(),
                sets: sets.map(Clone::clone),
                no_choice,
            });
        };
        match [one.removal(record), other.removal(record)] {
            [Some(_), Some(_)] => continue,
            [None, None] => {}
            [removed, others_removal] => {
                let any = |fields: &BTreeMap<String, FieldChange>| fields.values().next().cloned();
                let first = removed.cloned().or_else(|| any(fields));
                let second = others_removal.cloned().or_else(|| any(others));
                if let (Some(first), Some(second)) = (first, second) {
                    let field = ProvenanceTracker::delete_key(record);
                    add(field, [&first, &second], Some(NoChoice::Removed));
                }
                continue;
            }
        }
        for (field, set) in fields {
            let near = (others.iter()).filter(|(near, _)| {
                *near == field || is_gff(record) && (is_part(field, near) || is_part(near, field))
            });
            for (near, others_set) in near {
                let (Some(op), Some(others_op)) = (&set.op, &others_set.op) else {
                    continue;
                };
                if near == field && same(record, op, others_op) {
                    continue;
                }
                let list = changes_list(op) || changes_list(others_op);
                let longer = if near.len() > field.len() {
                    near
                } else {
                    field
                };
                add(longer, [set, others_set], list.then_some(NoChoice::List));
            }
        }
    }
    found
}

/// Whether both mods set the field `field` of `record` to the same value. The
/// name of the field is in small letters.
pub fn agree(one: &ModChanges, other: &ModChanges, record: &RecordId, field: &str) -> bool {
    let ops = [one, other].map(|changes| changes.get(record, field)?.op.as_ref());
    match ops {
        [Some(one), Some(other)] => same(record, one, other),
        _ => false,
    }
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
