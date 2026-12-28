//! Valid TOML `*.rec.toml` record-patch parser.
//!
//! Supported operations are strictly valid TOML:
//! - `deleted = true` (record tombstone)
//! - Scalar / array / nested table field overrides
//! - `{ ref_row = "<table>:<label>" }` (post-merge 2DA row-index reference)
//! - `{ add = [...], remove = [...] }` (list additions/removals)
//! - `{ clear = true }` (blank 2DA cell / remove GFF field)
//!
//! A record of new content (`<owner>:<kind>/<name>`) needs `schema = 1` at the
//! top of its file. Its nested tables are read down to the single field, so the
//! key in [`RecordPatch::fields`] is a path such as `seats.pilot.kind`, and two
//! mods that change two fields of one seat do not get in each other's way.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use toml_edit::{Array, Document, Item, Key, Table, TableLike, Value};

use crate::content::RECORD_SCHEMA;
use crate::db::is_locstring_table;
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
    /// The line of each field in the file, for the messages about a record of
    /// new content. Records of a game's own data have no lines here.
    pub lines: BTreeMap<String, u32>,
}

impl RecordPatch {
    /// The fields in the order in which the game applies them. A whole field
    /// comes before its parts, so that `"Stats.Str"` counts more than `Stats`
    /// in the same record.
    pub(crate) fn in_order(&self) -> Vec<(&String, &FieldOp)> {
        let mut fields: Vec<_> = self.fields.iter().collect();
        fields.sort_by_key(|(name, _)| name.matches('.').count());
        fields
    }

    /// The smallest fields that the patch changes, in the order of
    /// [`Self::in_order`]. `Stats = { Str = 18 }` and `"Stats.Str" = 18` are
    /// the same change of a GFF file, so both are the field `Stats.Str`.
    pub(crate) fn smallest_fields(&self) -> Vec<(String, FieldOp)> {
        let is_gff = is_gff(&self.record);
        let mut found = Vec::new();
        for (name, op) in self.in_order() {
            match op {
                FieldOp::Set(value) if is_gff => add_smallest(name, value, &mut found),
                _ => found.push((name.clone(), op.clone())),
            }
        }
        found
    }
}

/// Whether the fields of `record` can have parts, such as `Stats` with
/// `Stats.Str`.
pub(crate) fn is_gff(record: &RecordId) -> bool {
    matches!(
        record,
        RecordId::OverrideGff { .. } | RecordId::ModuleGff { .. }
    )
}

/// Adds the field `name` with the value `value` to `found`, or its parts when
/// it has some. A name with a dot inside a table is no path, so such a table
/// stays whole.
fn add_smallest(name: &str, value: &FieldValue, found: &mut Vec<(String, FieldOp)>) {
    match value {
        FieldValue::Table(parts)
            if !parts.is_empty()
                && !is_locstring_table(parts)
                && parts.keys().all(|part| !part.contains('.')) =>
        {
            for (part, value) in parts {
                add_smallest(&format!("{name}.{part}"), value, found);
            }
        }
        _ => found.push((name.to_string(), FieldOp::Set(value.clone()))),
    }
}

/// Parses one `*.rec.toml` document (single top-level record or `[[records]]` array).
pub fn parse_record_toml(toml_src: &str, source_file: &str) -> Result<Vec<RecordPatch>, String> {
    // This form of the document knows where each key is in the text.
    let doc = Document::parse(toml_src)
        .map_err(|err| format!("{source_file}: invalid TOML syntax: {err}"))?;

    let schema = match doc.get("schema") {
        None => None,
        Some(item) => Some(item.as_integer().ok_or_else(|| {
            format!("{source_file}: `schema` must be a whole number, such as `schema = 1`")
        })?),
    };
    if let Some(schema) = schema.filter(|schema| *schema != RECORD_SCHEMA) {
        return Err(format!(
            "{source_file}: the file has `schema = {schema}`, and this version of kjk reads `schema = {RECORD_SCHEMA}`"
        ));
    }
    let checked = |patches: Vec<RecordPatch>| match (patches.iter())
        .find(|patch| schema.is_none() && patch.record.is_content())
    {
        None => Ok(patches),
        Some(patch) => Err(format!(
            "{source_file}: the file needs `schema = {RECORD_SCHEMA}` in its first line, because {} is a record of new content",
            patch.record
        )),
    };

    let has_single = doc.get("record").is_some();
    let has_array = doc.get("records").is_some();
    if has_single && has_array {
        return Err(format!(
            "{source_file}: cannot mix top-level `record` with `[[records]]`"
        ));
    }

    if let Some(records_item) = doc.get("records") {
        for (key, _) in doc.iter() {
            if !matches!(key, "records" | "schema") {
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
                toml_src,
            )?);
        }
        return checked(out);
    }

    if has_single {
        for (key, _) in doc.iter() {
            if !matches!(key, "record" | "deleted" | "fields" | "schema") {
                return Err(format!(
                    "{source_file}: unknown top-level key `{key}` (expected `schema`, `record`, `deleted`, or `fields`)"
                ));
            }
        }
        let mut table = doc.as_table().clone();
        table.remove("schema");
        let patch = parse_entry_table(&table, source_file, source_file, toml_src)?;
        return checked(vec![patch]);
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

fn parse_entry_table(
    tbl: &Table,
    context: &str,
    source_file: &str,
    toml_src: &str,
) -> Result<RecordPatch, String> {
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
    let mut lines = BTreeMap::new();
    if let Some(fields_item) = tbl.get("fields") {
        let sub = fields_item
            .as_table_like()
            .ok_or_else(|| format!("{context}: `fields` must be a TOML table"))?;
        let mut seen_lower = BTreeSet::new();
        if record.is_content() {
            let mut content = ContentFields {
                toml_src,
                fields: &mut fields,
                lines: &mut lines,
            };
            content.read(sub, "", context)?;
        }
        for (key, item) in sub.iter().filter(|_| !record.is_content()) {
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

    let patch = RecordPatch {
        record,
        deleted,
        fields,
        source_file: source_file.to_string(),
        lines,
    };
    if is_gff(&patch.record) {
        validate_gff_patch_labels(&patch, context)?;
    }

    Ok(patch)
}

/// The fields of a record of new content, each by its path.
struct ContentFields<'a> {
    toml_src: &'a str,
    fields: &'a mut BTreeMap<String, FieldOp>,
    lines: &'a mut BTreeMap<String, u32>,
}

impl ContentFields<'_> {
    /// Reads `table`, which is at `path` in the record.
    fn read(&mut self, table: &dyn TableLike, path: &str, context: &str) -> Result<(), String> {
        for (key, item) in table.iter() {
            let name = key.to_ascii_lowercase();
            let path = record_types::join(path, &name);
            let context_here = format!("{context}.fields.{path}");
            // A faction names other factions so (`default_relations`).
            let is_id = || RecordId::parse(&name).is_ok_and(|id| id.is_content());
            // A set of parts names a place on another part so (`turret_top/left`).
            let is_place = || {
                name.split_once('/').is_some_and(|(below, own)| {
                    crate::content::valid_name(below) && crate::content::valid_name(own)
                })
            };
            if !crate::content::valid_name(&name) && !is_place() && !is_id() {
                return Err(format!(
                    "{context_here}: the name of a field may contain only letters, digits, `_` and `-`. It can also be two such names with a `/` between them, or the id of a record"
                ));
            }
            let op = match item.as_table_like() {
                None => parse_field_op_item(item, &context_here)?,
                Some(inside) => match try_parse_special_op(inside, &context_here)? {
                    Some(op) => op,
                    None if inside.is_empty() => FieldOp::Set(FieldValue::Table(BTreeMap::new())),
                    // A text of a game's talk table is one value.
                    None if inside.contains_key("strref") => FieldOp::Set(FieldValue::Table(
                        parse_table_like_map(inside, &context_here)?,
                    )),
                    None => {
                        self.read(inside, &path, context)?;
                        continue;
                    }
                },
            };
            if let Some(span) = table.key(key).and_then(Key::span) {
                let before = self.toml_src.bytes().take(span.start);
                let line = 1 + before.filter(|byte| *byte == b'\n').count();
                self.lines.insert(path.clone(), line as u32);
            }
            if self.fields.insert(path, op).is_some() {
                return Err(format!("{context_here}: the field is there twice"));
            }
        }
        Ok(())
    }
}

fn parse_field_op_item(item: &Item, context: &str) -> Result<FieldOp, String> {
    match item {
        Item::Value(val) => parse_field_op_value(val, context),
        Item::Table(tbl) => parse_field_op_table(tbl, context),
        Item::ArrayOfTables(aot) => {
            let mut arr = Vec::with_capacity(aot.len());
            for (idx, tbl) in aot.iter().enumerate() {
                arr.push(FieldValue::Table(parse_table_like_map(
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
        Value::InlineTable(tbl) => parse_field_op_table(tbl, context),
        other => Ok(FieldOp::Set(parse_value(other, context)?)),
    }
}

fn parse_field_op_table(tbl: &dyn TableLike, context: &str) -> Result<FieldOp, String> {
    if let Some(op) = try_parse_special_op(tbl, context)? {
        return Ok(op);
    }
    Ok(FieldOp::Set(FieldValue::Table(parse_table_like_map(
        tbl, context,
    )?)))
}

fn try_parse_ref_row_table(
    tbl: &dyn TableLike,
    context: &str,
) -> Result<Option<FieldValue>, String> {
    let Some(item) = tbl.get("ref_row") else {
        return Ok(None);
    };
    if tbl.len() != 1 {
        return Err(format!(
            "{context}: `ref_row` inline table cannot contain other keys"
        ));
    }
    let raw = item
        .as_str()
        .ok_or_else(|| format!("{context}: `ref_row` must be a string \"<table>:<label>\""))?;
    let (table, label) = parse_ref_row(raw, context)?;
    Ok(Some(FieldValue::RefRow { table, label }))
}

fn try_parse_special_op(tbl: &dyn TableLike, context: &str) -> Result<Option<FieldOp>, String> {
    if let Some(ref_val) = try_parse_ref_row_table(tbl, context)? {
        return Ok(Some(FieldOp::Set(ref_val)));
    }

    if let Some(clear_item) = tbl.get("clear") {
        if tbl.len() != 1 {
            return Err(format!(
                "{context}: `clear` inline table cannot contain other keys"
            ));
        }
        let b = clear_item
            .as_bool()
            .ok_or_else(|| format!("{context}: `clear` must be boolean `true`"))?;
        if !b {
            return Err(format!("{context}: `clear = false` is invalid"));
        }
        return Ok(Some(FieldOp::Clear));
    }

    if tbl.contains_key("add") || tbl.contains_key("remove") {
        for (k, _) in tbl.iter() {
            if !matches!(k, "add" | "remove") {
                return Err(format!(
                    "{context}: list operation (`add`/`remove`) cannot contain key `{k}`"
                ));
            }
        }
        let add = match tbl.get("add") {
            Some(item) => parse_array_item(item, &format!("{context}.add"))?,
            None => Vec::new(),
        };
        let remove = match tbl.get("remove") {
            Some(item) => parse_array_item(item, &format!("{context}.remove"))?,
            None => Vec::new(),
        };
        return Ok(Some(FieldOp::ListMut { add, remove }));
    }

    Ok(None)
}

fn parse_array_item(item: &Item, context: &str) -> Result<Vec<FieldValue>, String> {
    match item {
        Item::Value(v) => {
            let arr = v
                .as_array()
                .ok_or_else(|| format!("{context}: expected TOML array"))?;
            parse_array(arr, context)
        }
        Item::ArrayOfTables(aot) => {
            let mut out = Vec::with_capacity(aot.len());
            for (idx, tbl) in aot.iter().enumerate() {
                out.push(FieldValue::Table(parse_table_like_map(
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
            if let Some(ref_val) = try_parse_ref_row_table(tbl, context)? {
                return Ok(ref_val);
            }
            Ok(FieldValue::Table(parse_table_like_map(tbl, context)?))
        }
        Item::ArrayOfTables(aot) => {
            let mut out = Vec::with_capacity(aot.len());
            for (idx, tbl) in aot.iter().enumerate() {
                out.push(FieldValue::Table(parse_table_like_map(
                    tbl,
                    &format!("{context}[{idx}]"),
                )?));
            }
            Ok(FieldValue::Array(out))
        }
        Item::None => Err(format!("{context}: empty TOML item")),
    }
}

fn parse_table_like_map(
    tbl: &dyn TableLike,
    context: &str,
) -> Result<BTreeMap<String, FieldValue>, String> {
    if tbl.contains_key("add") || tbl.contains_key("remove") || tbl.contains_key("clear") {
        return Err(format!(
            "{context}: special operation (`add`/`remove`/`clear`) is only valid at field level"
        ));
    }
    let mut map = BTreeMap::new();
    for (k, item) in tbl.iter() {
        map.insert(
            k.to_string(),
            parse_item_value(item, &format!("{context}.{k}"))?,
        );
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
            if let Some(ref_val) = try_parse_ref_row_table(tbl, context)? {
                return Ok(ref_val);
            }
            Ok(FieldValue::Table(parse_table_like_map(tbl, context)?))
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

/// Validates a single GFF field label against Odyssey's 16-byte ASCII label limit.
pub(crate) fn validate_gff_label(label: &str, context: &str) -> Result<(), String> {
    if label.is_empty() {
        return Err(format!("{context}: empty GFF field label"));
    }
    if !label.is_ascii() || label.as_bytes().contains(&0) {
        return Err(format!(
            "{context}: GFF field label {label:?} must be ASCII without NUL bytes"
        ));
    }
    if label.len() > 16 {
        return Err(format!(
            "{context}: GFF field label {label:?} exceeds 16-byte GFF limit ({} bytes)",
            label.len()
        ));
    }
    Ok(())
}

fn validate_gff_value_labels(
    val: &FieldValue,
    context: &str,
    require_table_items: bool,
) -> Result<(), String> {
    match val {
        FieldValue::Table(map) => {
            for (k, v) in map {
                if k != "__struct_id" {
                    validate_gff_label(k, &format!("{context}.{k}"))?;
                }
                validate_gff_value_labels(v, &format!("{context}.{k}"), false)?;
            }
        }
        FieldValue::Array(items) => {
            for (idx, item) in items.iter().enumerate() {
                if require_table_items && !matches!(item, FieldValue::Table(_)) {
                    return Err(format!("{context}[{idx}]: list elements must be tables"));
                }
                validate_gff_value_labels(item, &format!("{context}[{idx}]"), false)?;
            }
        }
        FieldValue::Bool(_)
        | FieldValue::Int(_)
        | FieldValue::Float(_)
        | FieldValue::Str(_)
        | FieldValue::RefRow { .. } => {}
    }
    Ok(())
}

fn validate_gff_patch_labels(patch: &RecordPatch, context: &str) -> Result<(), String> {
    for (field_path, op) in &patch.fields {
        for seg in field_path.split('.') {
            if seg != "__struct_id" {
                validate_gff_label(seg, &format!("{context}.fields.{field_path}"))?;
            }
        }
        let field_ctx = format!("{context}.fields.{field_path}");
        match op {
            FieldOp::Clear => {}
            FieldOp::Set(val) => validate_gff_value_labels(val, &field_ctx, false)?,
            FieldOp::ListMut { add, remove } => {
                for (idx, item) in add.iter().enumerate() {
                    validate_gff_value_labels(item, &format!("{field_ctx}.add[{idx}]"), true)?;
                }
                for (idx, item) in remove.iter().enumerate() {
                    validate_gff_value_labels(item, &format!("{field_ctx}.remove[{idx}]"), false)?;
                }
            }
        }
    }
    Ok(())
}

/// Validates a parsed [`RecordPatch`] offline (without requiring an install):
/// rejects 2DA `ListMut`/non-scalar operations and GFF labels exceeding 16 bytes.
pub fn validate_patch_offline(patch: &RecordPatch) -> Result<(), String> {
    let context = format!("{} ({})", patch.source_file, patch.record);
    if patch.deleted {
        if !patch.fields.is_empty() {
            return Err(format!(
                "{context}: tombstone (`deleted = true`) cannot also specify `[fields]`"
            ));
        }
        return Ok(());
    }
    if patch.fields.is_empty() {
        return Err(format!(
            "{context}: patch must set at least one field or `deleted = true`"
        ));
    }
    match &patch.record {
        RecordId::TwoDa { .. } => {
            for (col_name, op) in &patch.fields {
                if col_name.trim().is_empty() {
                    return Err(format!("{context}: empty 2DA column name"));
                }
                match op {
                    FieldOp::Clear => {}
                    FieldOp::ListMut { .. } => {
                        return Err(format!(
                            "{context}: column `{col_name}`: list operations (`add`/`remove`) are not valid for 2DA cells"
                        ));
                    }
                    FieldOp::Set(val) => {
                        if matches!(val, FieldValue::Array(_) | FieldValue::Table(_)) {
                            return Err(format!(
                                "{context}: column `{col_name}` requires scalar 2DA cell value"
                            ));
                        }
                    }
                }
            }
            Ok(())
        }
        RecordId::OverrideGff { .. } | RecordId::ModuleGff { .. } => {
            validate_gff_patch_labels(patch, &patch.source_file)?;
            for (field_path, op) in &patch.fields {
                if let FieldOp::ListMut { add, .. } = op {
                    for (idx, item) in add.iter().enumerate() {
                        if !matches!(item, FieldValue::Table(_)) {
                            return Err(format!(
                                "{context}: `{field_path}.add[{idx}]` list elements must be tables"
                            ));
                        }
                    }
                }
                if let FieldOp::Set(FieldValue::Array(items)) = op {
                    for (idx, item) in items.iter().enumerate() {
                        if !matches!(item, FieldValue::Table(_)) {
                            return Err(format!(
                                "{context}: `{field_path}[{idx}]` list elements must be tables"
                            ));
                        }
                    }
                }
            }
            Ok(())
        }
        RecordId::Custom { .. } => Ok(()),
        // What a field may contain depends on the kind of the record. The crate
        // that owns the kind checks it on the merged record.
        RecordId::Content { .. } => Ok(()),
    }
}
