//! Valid TOML `*.rec.toml` record-patch parser.
//!
//! Supported operations are strictly valid TOML:
//! - `deleted = true` (record tombstone)
//! - Scalar / array / nested table field overrides
//! - `{ ref_row = "<table>:<label>" }` (post-merge 2DA row-index reference)
//! - `{ add = [...], remove = [...] }` (list additions/removals)
//! - `{ clear = true }` (blank 2DA cell / remove GFF field)

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use toml_edit::{Array, DocumentMut, InlineTable, Item, Table, Value};

use crate::id::RecordId;

/// Parsed record-level value, including nested `{ ref_row = "<table>:<label>" }`.
#[derive(Clone, Debug, PartialEq)]
pub enum FieldValue {
    Bool(bool),
    Int(i64),
    Float(f64),
    Str(String),
    RefRow { table: String, label: String },
    Array(Vec<FieldValue>),
    Table(BTreeMap<String, FieldValue>),
}

/// Supported TOML field mutation operation in `[fields]` / `[records.fields]`.
#[derive(Clone, Debug, PartialEq)]
pub enum FieldOp {
    Set(FieldValue),
    ListMut {
        add: Vec<FieldValue>,
        remove: Vec<FieldValue>,
    },
    Clear,
}

/// One parsed record patch targeting a single [`RecordId`].
#[derive(Clone, Debug, PartialEq)]
pub struct RecordPatch {
    pub record: RecordId,
    pub deleted: bool,
    pub fields: BTreeMap<String, FieldOp>,
    pub source_file: String,
}

/// Parses one `*.rec.toml` document (single top-level record or `[[records]]` array).
pub fn parse_record_toml(toml_src: &str, source_file: &str) -> Result<Vec<RecordPatch>, String> {
    let doc: DocumentMut = toml_src
        .parse()
        .map_err(|err| format!("{source_file}: invalid TOML syntax: {err}"))?;

    let has_single = doc.get("record").is_some();
    let has_array = doc.get("records").is_some();
    if has_single && has_array {
        return Err(format!(
            "{source_file}: cannot mix top-level `record` with `[[records]]`"
        ));
    }

    if let Some(records_item) = doc.get("records") {
        for (key, _) in doc.iter() {
            if key != "records" {
                return Err(format!(
                    "{source_file}: unexpected top-level key `{key}` alongside `[[records]]`"
                ));
            }
        }
        let arr = records_item.as_array_of_tables().ok_or_else(|| {
            format!("{source_file}: `records` must be an array of tables (`[[records]]`)")
        })?;
        if arr.is_empty() {
            return Err(format!("{source_file}: `[[records]]` cannot be empty"));
        }
        let mut out = Vec::with_capacity(arr.len());
        for (idx, tbl) in arr.iter().enumerate() {
            out.push(parse_entry_table(
                tbl,
                &format!("{source_file} [[records]][{idx}]"),
                source_file,
            )?);
        }
        return Ok(out);
    }

    if has_single {
        for (key, _) in doc.iter() {
            if !matches!(key, "record" | "deleted" | "fields") {
                return Err(format!(
                    "{source_file}: unknown top-level key `{key}` (expected `record`, `deleted`, or `fields`)"
                ));
            }
        }
        return Ok(vec![parse_entry_table(
            doc.as_table(),
            source_file,
            source_file,
        )?]);
    }

    Err(format!(
        "{source_file}: missing `record = \"...\"` or `[[records]]` entries"
    ))
}

/// Reads and parses a `*.rec.toml` file from disk.
pub fn parse_record_file(path: &Path, display_name: &str) -> Result<Vec<RecordPatch>, String> {
    let text = fs::read_to_string(path)
        .map_err(|err| format!("failed reading {}: {err}", path.display()))?;
    parse_record_toml(&text, display_name)
}

fn parse_entry_table(tbl: &Table, context: &str, source_file: &str) -> Result<RecordPatch, String> {
    for (key, _) in tbl.iter() {
        if !matches!(key, "record" | "deleted" | "fields") {
            return Err(format!(
                "{context}: unknown key `{key}` (expected `record`, `deleted`, or `fields`)"
            ));
        }
    }

    let raw_id = tbl
        .get("record")
        .and_then(|v| v.as_str())
        .ok_or_else(|| format!("{context}: missing string `record`"))?;
    let record = RecordId::parse(raw_id).map_err(|err| format!("{context}: {err}"))?;

    let deleted = match tbl.get("deleted") {
        None => false,
        Some(item) => item
            .as_bool()
            .ok_or_else(|| format!("{context}: `deleted` must be a boolean"))?,
    };

    let mut fields = BTreeMap::new();
    if let Some(fields_item) = tbl.get("fields") {
        let mut seen_lower = BTreeSet::new();
        match fields_item {
            Item::Table(sub) => {
                for (key, item) in sub.iter() {
                    let lower = key.to_ascii_lowercase();
                    if !seen_lower.insert(lower) {
                        return Err(format!(
                            "{context}: duplicate case-insensitive field key {key:?}"
                        ));
                    }
                    fields.insert(
                        key.to_string(),
                        parse_field_op_item(item, &format!("{context}.fields.{key}"))?,
                    );
                }
            }
            Item::Value(Value::InlineTable(sub)) => {
                for (key, val) in sub.iter() {
                    let lower = key.to_ascii_lowercase();
                    if !seen_lower.insert(lower) {
                        return Err(format!(
                            "{context}: duplicate case-insensitive field key {key:?}"
                        ));
                    }
                    fields.insert(
                        key.to_string(),
                        parse_field_op_value(val, &format!("{context}.fields.{key}"))?,
                    );
                }
            }
            _ => {
                return Err(format!("{context}: `fields` must be a TOML table"));
            }
        }
    }

    if deleted && !fields.is_empty() {
        return Err(format!(
            "{context}: tombstone (`deleted = true`) cannot also specify `[fields]`"
        ));
    }
    if !deleted && fields.is_empty() {
        return Err(format!(
            "{context}: patch must set at least one field or `deleted = true`"
        ));
    }

    Ok(RecordPatch {
        record,
        deleted,
        fields,
        source_file: source_file.to_string(),
    })
}

fn parse_field_op_item(item: &Item, context: &str) -> Result<FieldOp, String> {
    match item {
        Item::Value(val) => parse_field_op_value(val, context),
        Item::Table(tbl) => parse_field_op_kvs(tbl.iter(), context),
        Item::ArrayOfTables(aot) => {
            let mut arr = Vec::with_capacity(aot.len());
            for (idx, tbl) in aot.iter().enumerate() {
                arr.push(FieldValue::Table(parse_table_map(
                    tbl,
                    &format!("{context}[{idx}]"),
                )?));
            }
            Ok(FieldOp::Set(FieldValue::Array(arr)))
        }
        Item::None => Err(format!("{context}: empty TOML item")),
    }
}

fn parse_field_op_value(val: &Value, context: &str) -> Result<FieldOp, String> {
    match val {
        Value::InlineTable(tbl) => parse_inline_op(tbl, context),
        other => Ok(FieldOp::Set(parse_value(other, context)?)),
    }
}

fn parse_inline_op(tbl: &InlineTable, context: &str) -> Result<FieldOp, String> {
    let keys: Vec<&str> = tbl.iter().map(|(k, _)| k).collect();
    if let Some(op) = try_parse_special_op(&keys, |k| tbl.get(k).map(SpecialArg::Val), context)? {
        return Ok(op);
    }
    Ok(FieldOp::Set(FieldValue::Table(parse_inline_map(
        tbl, context,
    )?)))
}

fn parse_field_op_kvs<'a, I>(iter: I, context: &str) -> Result<FieldOp, String>
where
    I: Iterator<Item = (&'a str, &'a Item)>,
{
    let items: Vec<(&str, &Item)> = iter.collect();
    let keys: Vec<&str> = items.iter().map(|(k, _)| *k).collect();
    if let Some(op) = try_parse_special_op(
        &keys,
        |k| {
            items
                .iter()
                .find(|(ik, _)| *ik == k)
                .map(|(_, item)| SpecialArg::Item(item))
        },
        context,
    )? {
        return Ok(op);
    }
    let mut map = BTreeMap::new();
    for (k, item) in items {
        map.insert(
            k.to_string(),
            parse_item_value(item, &format!("{context}.{k}"))?,
        );
    }
    Ok(FieldOp::Set(FieldValue::Table(map)))
}

enum SpecialArg<'a> {
    Val(&'a Value),
    Item(&'a Item),
}

fn try_parse_special_op<'a, F>(
    keys: &[&str],
    get: F,
    context: &str,
) -> Result<Option<FieldOp>, String>
where
    F: Fn(&str) -> Option<SpecialArg<'a>>,
{
    let has_ref = keys.contains(&"ref_row");
    let has_clear = keys.contains(&"clear");
    let has_add = keys.contains(&"add");
    let has_remove = keys.contains(&"remove");

    if has_ref {
        if keys.len() != 1 {
            return Err(format!(
                "{context}: `ref_row` inline table cannot contain other keys"
            ));
        }
        let raw = match get("ref_row") {
            Some(SpecialArg::Val(v)) => v.as_str(),
            Some(SpecialArg::Item(i)) => i.as_str(),
            None => None,
        }
        .ok_or_else(|| format!("{context}: `ref_row` must be a string \"<table>:<label>\""))?;
        let (table, label) = parse_ref_row(raw, context)?;
        return Ok(Some(FieldOp::Set(FieldValue::RefRow { table, label })));
    }

    if has_clear {
        if keys.len() != 1 {
            return Err(format!(
                "{context}: `clear` inline table cannot contain other keys"
            ));
        }
        let b = match get("clear") {
            Some(SpecialArg::Val(v)) => v.as_bool(),
            Some(SpecialArg::Item(i)) => i.as_bool(),
            None => None,
        }
        .ok_or_else(|| format!("{context}: `clear` must be boolean `true`"))?;
        if !b {
            return Err(format!("{context}: `clear = false` is invalid"));
        }
        return Ok(Some(FieldOp::Clear));
    }

    if has_add || has_remove {
        for k in keys {
            if !matches!(*k, "add" | "remove") {
                return Err(format!(
                    "{context}: list operation (`add`/`remove`) cannot contain key `{k}`"
                ));
            }
        }
        let add = match get("add") {
            Some(SpecialArg::Val(v)) => parse_array_val(v, &format!("{context}.add"))?,
            Some(SpecialArg::Item(i)) => parse_array_item(i, &format!("{context}.add"))?,
            None => Vec::new(),
        };
        let remove = match get("remove") {
            Some(SpecialArg::Val(v)) => parse_array_val(v, &format!("{context}.remove"))?,
            Some(SpecialArg::Item(i)) => parse_array_item(i, &format!("{context}.remove"))?,
            None => Vec::new(),
        };
        return Ok(Some(FieldOp::ListMut { add, remove }));
    }

    Ok(None)
}

fn parse_array_val(val: &Value, context: &str) -> Result<Vec<FieldValue>, String> {
    let arr = val
        .as_array()
        .ok_or_else(|| format!("{context}: expected TOML array"))?;
    parse_array(arr, context)
}

fn parse_array_item(item: &Item, context: &str) -> Result<Vec<FieldValue>, String> {
    match item {
        Item::Value(v) => parse_array_val(v, context),
        Item::ArrayOfTables(aot) => {
            let mut out = Vec::with_capacity(aot.len());
            for (idx, tbl) in aot.iter().enumerate() {
                out.push(FieldValue::Table(parse_table_map(
                    tbl,
                    &format!("{context}[{idx}]"),
                )?));
            }
            Ok(out)
        }
        _ => Err(format!("{context}: expected TOML array")),
    }
}

fn parse_array(arr: &Array, context: &str) -> Result<Vec<FieldValue>, String> {
    let mut out = Vec::with_capacity(arr.len());
    for (idx, elem) in arr.iter().enumerate() {
        out.push(parse_value(elem, &format!("{context}[{idx}]"))?);
    }
    Ok(out)
}

fn parse_item_value(item: &Item, context: &str) -> Result<FieldValue, String> {
    match item {
        Item::Value(v) => parse_value(v, context),
        Item::Table(tbl) => {
            if tbl.contains_key("ref_row") && tbl.len() == 1 {
                let raw = tbl
                    .get("ref_row")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| format!("{context}: `ref_row` must be a string"))?;
                let (table, label) = parse_ref_row(raw, context)?;
                return Ok(FieldValue::RefRow { table, label });
            }
            Ok(FieldValue::Table(parse_table_map(tbl, context)?))
        }
        Item::ArrayOfTables(aot) => {
            let mut out = Vec::with_capacity(aot.len());
            for (idx, tbl) in aot.iter().enumerate() {
                out.push(FieldValue::Table(parse_table_map(
                    tbl,
                    &format!("{context}[{idx}]"),
                )?));
            }
            Ok(FieldValue::Array(out))
        }
        Item::None => Err(format!("{context}: empty TOML item")),
    }
}

fn parse_table_map(tbl: &Table, context: &str) -> Result<BTreeMap<String, FieldValue>, String> {
    let mut map = BTreeMap::new();
    for (k, item) in tbl.iter() {
        map.insert(
            k.to_string(),
            parse_item_value(item, &format!("{context}.{k}"))?,
        );
    }
    Ok(map)
}

fn parse_inline_map(
    tbl: &InlineTable,
    context: &str,
) -> Result<BTreeMap<String, FieldValue>, String> {
    if tbl.contains_key("add") || tbl.contains_key("remove") || tbl.contains_key("clear") {
        return Err(format!(
            "{context}: special operation (`add`/`remove`/`clear`) is only valid at field level"
        ));
    }
    let mut map = BTreeMap::new();
    for (k, v) in tbl.iter() {
        map.insert(k.to_string(), parse_value(v, &format!("{context}.{k}"))?);
    }
    Ok(map)
}

fn parse_value(val: &Value, context: &str) -> Result<FieldValue, String> {
    match val {
        Value::Boolean(b) => Ok(FieldValue::Bool(*b.value())),
        Value::Integer(i) => Ok(FieldValue::Int(*i.value())),
        Value::Float(f) => Ok(FieldValue::Float(*f.value())),
        Value::String(s) => Ok(FieldValue::Str(s.value().clone())),
        Value::Array(arr) => Ok(FieldValue::Array(parse_array(arr, context)?)),
        Value::InlineTable(tbl) => {
            if tbl.contains_key("ref_row") {
                if tbl.len() != 1 {
                    return Err(format!(
                        "{context}: `ref_row` inline table cannot contain other keys"
                    ));
                }
                let raw = tbl
                    .get("ref_row")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| format!("{context}: `ref_row` must be a string"))?;
                let (table, label) = parse_ref_row(raw, context)?;
                return Ok(FieldValue::RefRow { table, label });
            }
            Ok(FieldValue::Table(parse_inline_map(tbl, context)?))
        }
        Value::Datetime(_) => Err(format!(
            "{context}: TOML datetime is not a valid record value"
        )),
    }
}

fn parse_ref_row(raw: &str, context: &str) -> Result<(String, String), String> {
    let trimmed = raw.trim();
    let (table_raw, label_raw) = trimmed.split_once(':').ok_or_else(|| {
        format!("{context}: invalid `ref_row` {raw:?}; expected \"<table>:<label>\"")
    })?;
    let table = table_raw.trim().to_ascii_lowercase();
    let label = label_raw.trim().to_ascii_lowercase();
    if table.is_empty() || label.is_empty() || table.contains('/') || label.contains('/') {
        return Err(format!(
            "{context}: invalid `ref_row` {raw:?}; expected \"<table>:<label>\""
        ));
    }
    Ok((table, label))
}
