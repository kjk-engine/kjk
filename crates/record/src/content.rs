//! Records of new content, such as vehicles, parts and planets.
//!
//! Such a record is no row of a game's table and no file of a game. Its id is
//! `<owner>:<kind>/<name>`, and the owner is a mod or a crate of kjk. Several
//! mods can change one record. Their changes are merged down to the single
//! field, so one mod can add a gun to a ship while another one changes the
//! ship's engine.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;

use level_data::AreaFile;
use record_types::{CatalogError, FieldError};
use serde_json::{Map, Number, Value};
use vfs::Game;

use crate::db::FieldOrigin;
use crate::id::RecordId;
use crate::patch::{FieldOp, FieldValue, RecordPatch, parse_record_toml};

/// The version of the record format that every file of new content starts with
/// (`schema = 1`).
pub const RECORD_SCHEMA: i64 = 1;

/// The path of the table or the list that the field at `path` is in. The path of the
/// first box of a hull is `hull[0]`. The id of a record in a path stands in quotes
/// (`record_types::join`).
fn above(path: &str) -> Option<&str> {
    let mut is_quoted = false;
    let ends = path.bytes().enumerate().filter(|(_, letter)| {
        is_quoted ^= *letter == b'"';
        matches!(letter, b'.' | b'[') && !is_quoted
    });
    ends.last().map(|(end, _)| &path[..end])
}

/// One record of new content with the changes of every mod in it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ContentRecord {
    fields: BTreeMap<String, FieldValue>,
    /// Who wrote each field last, by the field's path (`seats.pilot.kind`).
    origins: BTreeMap<String, FieldOrigin>,
}

impl ContentRecord {
    pub fn fields(&self) -> &BTreeMap<String, FieldValue> {
        &self.fields
    }

    /// The fields as JSON, from which the typed form of the record is read.
    pub fn json(&self) -> Result<Value, String> {
        table_json(&self.fields, "")
    }

    /// Who wrote the field at `path` last. A field that nobody wrote has the
    /// origin of the table it would be in.
    pub fn origin(&self, path: &str) -> Option<&FieldOrigin> {
        let mut at = path;
        loop {
            let found = self.origins.get(at).or_else(|| {
                let inside = format!("{at}.");
                (self.origins.range(inside.clone()..).next())
                    .filter(|(path, _)| path.starts_with(&inside))
                    .map(|(_, origin)| origin)
            });
            if found.is_some() {
                return found;
            }
            match above(at) {
                Some(parent) => at = parent,
                None => return self.origins.values().next(),
            }
        }
    }

    /// The line of the field at `path` in the file that wrote it last. A field
    /// that nobody wrote has no line.
    pub fn line(&self, path: &str) -> Option<u32> {
        let inside = format!("{path}.");
        if let Some((_, first)) = (self.origins.range(inside.clone()..).next())
            .filter(|(path, _)| path.starts_with(&inside))
        {
            return first.line;
        }
        // The path can lead into a list, which is one value in the record.
        let mut at = path;
        loop {
            if let Some(origin) = self.origins.get(at) {
                return origin.line;
            }
            at = above(at)?;
        }
    }

    fn change(&mut self, path: &str, op: &FieldOp, origin: FieldOrigin) -> Result<(), String> {
        let mut table = &mut self.fields;
        let mut names = record_types::names(path);
        let last = names.pop().ok_or("a field has no name")?;
        for name in names {
            // Another mod can have removed the table already. Clearing a field in it must not
            // bring an empty table back.
            if matches!(op, FieldOp::Clear) && !table.contains_key(name) {
                return Ok(());
            }
            let next = (table.entry(name.to_string()))
                .or_insert_with(|| FieldValue::Table(BTreeMap::new()));
            let FieldValue::Table(inside) = next else {
                return Err(format!(
                    "field `{path}`: `{name}` is already one value and has no fields of its own"
                ));
            };
            table = inside;
        }
        match op {
            FieldOp::Clear => {
                table.remove(last);
            }
            // An empty table asks for the table and changes nothing in it.
            FieldOp::Set(FieldValue::Table(new)) if new.is_empty() => {
                let now = (table.entry(last.to_string()))
                    .or_insert_with(|| FieldValue::Table(BTreeMap::new()));
                if !matches!(now, FieldValue::Table(_)) {
                    return Err(format!("field `{path}` is already one value and no table"));
                }
            }
            FieldOp::Set(value) => {
                if matches!(table.get(last), Some(FieldValue::Table(inside))
                    if !inside.is_empty() && !crate::db::is_locstring_table(inside))
                {
                    return Err(format!(
                        "field `{path}` is a table of fields, so it cannot become one value"
                    ));
                }
                table.insert(last.to_string(), value.clone());
            }
            FieldOp::ListMut { add, remove } => {
                let now = (table.entry(last.to_string()))
                    .or_insert_with(|| FieldValue::Array(Vec::new()));
                let FieldValue::Array(list) = now else {
                    return Err(format!(
                        "field `{path}` is no list, so nothing can be added to it or removed from it"
                    ));
                };
                list.retain(|item| !remove.contains(item));
                for item in add {
                    if !list.contains(item) {
                        list.push(item.clone());
                    }
                }
            }
        }
        if matches!(op, FieldOp::Clear) {
            let inside = format!("{path}.");
            self.origins
                .retain(|at, _| at != path && !at.starts_with(&inside));
        } else {
            self.origins.insert(path.to_string(), origin);
        }
        Ok(())
    }
}

/// The files that records of new content name, by those names. The file
/// `collision/station.kjkcol` of the mod `my_mod` has the name
/// `my_mod:collision/station`.
pub type ContentFiles = BTreeMap<String, Arc<[u8]>>;

/// The merged records of new content, by their ids, and the files that they name.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ContentRecords {
    records: BTreeMap<RecordId, ContentRecord>,
    files: ContentFiles,
}

impl ContentRecords {
    /// Puts the changes of the mods in `patches` on top of these records, in
    /// the order of the list. Patches of a game's own records are left out.
    pub fn with(mut self, patches: &[(String, Vec<RecordPatch>)]) -> Result<Self, String> {
        for (mod_id, patches) in patches {
            for patch in patches.iter().filter(|patch| patch.record.is_content()) {
                self.apply(mod_id, patch)
                    .map_err(|err| format!("{} ({}): {err}", patch.source_file, patch.record))?;
            }
        }
        Ok(self)
    }

    fn apply(&mut self, mod_id: &str, patch: &RecordPatch) -> Result<(), String> {
        if patch.deleted {
            self.records.remove(&patch.record);
            return Ok(());
        }
        let record = self.records.entry(patch.record.clone()).or_default();
        for (path, op) in &patch.fields {
            let origin = FieldOrigin {
                mod_id: mod_id.to_string(),
                file: patch.source_file.clone(),
                line: patch.lines.get(path).copied(),
            };
            record.change(path, op, origin)?;
        }
        Ok(())
    }

    /// Adds the records of another crate. Two crates never have a record with
    /// the same id.
    pub fn add(&mut self, others: Self) -> Result<(), String> {
        for (id, record) in others.records {
            if self.records.contains_key(&id) {
                return Err(format!("the engine has a record `{id}` already"));
            }
            self.records.insert(id, record);
        }
        self.files.extend(others.files);
        Ok(())
    }

    /// Adds files that the records name. A file of the same name is replaced.
    pub fn with_files(mut self, files: ContentFiles) -> Self {
        self.files.extend(files);
        self
    }

    /// The files that the records can name.
    pub fn files(&self) -> &ContentFiles {
        &self.files
    }

    pub fn is_empty(&self) -> bool {
        self.records.is_empty()
    }

    pub fn len(&self) -> usize {
        self.records.len()
    }

    pub fn get(&self, id: &RecordId) -> Option<&ContentRecord> {
        self.records.get(id)
    }

    /// Every record, by rising id.
    pub fn iter(&self) -> impl Iterator<Item = (&RecordId, &ContentRecord)> {
        self.records.iter()
    }

    /// The records whose id has the kind `kind`, such as `vehicle`.
    pub fn of_kind(&self, kind: &str) -> impl Iterator<Item = (&RecordId, &ContentRecord)> {
        (self.records.iter()).filter(move |(id, _)| id.content_kind() == Some(kind))
    }
}

/// Records that count in one game only, such as the planets of KOTOR. A crate that is part of
/// a program adds them to the registry of the engine
/// (`EngineBuilder::registry::<GameRecords>`). Records for every game go to the registry
/// [`ContentRecords`] instead.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GameRecords(Vec<(Game, ContentRecords)>);

impl GameRecords {
    /// Adds the records of a crate for `game`. Two crates never have a record with the same
    /// id.
    pub fn add(&mut self, game: Game, records: ContentRecords) -> Result<(), String> {
        match self.0.iter_mut().find(|(own, _)| *own == game) {
            Some((_, own)) => own.add(records),
            None => {
                self.0.push((game, records));
                Ok(())
            }
        }
    }

    /// The records for `game`, if a crate has added any.
    pub fn of(&self, game: Game) -> Option<&ContentRecords> {
        (self.0.iter())
            .find(|(own, _)| *own == game)
            .map(|(_, records)| records)
    }
}

/// What a crate that is part of a program puts into the areas of a game, such as the airlocks at
/// the ports of the stations. The areas have it only in a world with flights. In every other game
/// they stay as they are. A crate adds its files to the registry of the engine
/// (`EngineBuilder::registry::<SpaceAreas>`), and they are written like those of a mod
/// (`areas/<module>.toml`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SpaceAreas(Vec<(Game, AreaFile)>);

impl SpaceAreas {
    /// Adds the area files `texts` of `game`. Every area has at most one of them.
    pub fn add(&mut self, game: Game, texts: &[&str]) -> Result<(), String> {
        for text in texts {
            let area = AreaFile::parse(text)?;
            if self.of(game).any(|own| own.module == area.module) {
                return Err(format!("the area {} has two files", area.module));
            }
            self.0.push((game, area));
        }
        Ok(())
    }

    /// The files for `game`.
    pub fn of(&self, game: Game) -> impl Iterator<Item = &AreaFile> {
        let own = self.0.iter().filter(move |(own, _)| *own == game);
        own.map(|(_, area)| area)
    }
}

/// The records in the files of the crate `owner`. Each file comes with its name.
pub fn own_records(owner: &str, files: &[(&str, &str)]) -> Result<ContentRecords, String> {
    let mut patches = Vec::new();
    for (name, text) in files {
        patches.extend(parse_record_toml(text, name)?);
    }
    ContentRecords::default().with(&[(owner.to_string(), patches)])
}

/// What is wrong with a record, and which mod wrote it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordProblem {
    /// The mod that wrote the wrong field last.
    pub mod_id: String,
    pub file: String,
    /// The line of the wrong field in the file. A field that is missing has no
    /// line.
    pub line: Option<u32>,
    pub error: CatalogError,
}

impl RecordProblem {
    /// Finds out who wrote the field that `error` is about.
    pub fn new(records: &ContentRecords, error: CatalogError) -> Self {
        let record = (records.iter())
            .find(|(id, _)| id.to_string() == error.record)
            .map(|(_, record)| record);
        let origin = record.and_then(|record| record.origin(&error.field.path));
        Self {
            mod_id: origin.map_or_else(String::new, |origin| origin.mod_id.clone()),
            file: origin.map_or_else(String::new, |origin| origin.file.clone()),
            line: record.and_then(|record| record.line(&error.field.path)),
            error,
        }
    }
}

impl fmt::Display for RecordProblem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.file)?;
        if let Some(line) = self.line {
            write!(f, ":{line}")?;
        }
        write!(f, " ({}): {}", self.mod_id, self.error)
    }
}

impl std::error::Error for RecordProblem {}

/// All of `problems`, each on a line of its own.
pub fn list_problems(problems: &[RecordProblem]) -> String {
    let lines: Vec<String> = problems.iter().map(ToString::to_string).collect();
    lines.join("\n")
}

/// Makes a catalog of the records of `kinds`. `build` gets their ids and their
/// fields and says everything that is wrong with them.
pub fn catalog_of<C>(
    records: &ContentRecords,
    kinds: &[&str],
    build: impl FnOnce(&[(String, Value)]) -> Result<C, Vec<CatalogError>>,
) -> Result<C, Vec<RecordProblem>> {
    let mut problems = Vec::new();
    let mut read = Vec::new();
    for (id, record) in records.iter() {
        if !id.content_kind().is_some_and(|kind| kinds.contains(&kind)) {
            continue;
        }
        match record.json() {
            Ok(json) => read.push((id.to_string(), json)),
            Err(says) => problems.push(CatalogError {
                record: id.to_string(),
                field: FieldError::new("", says),
            }),
        }
    }
    let built = build(&read);
    let built = built.map_err(|errors| problems.extend(errors));
    match built {
        Ok(catalog) if problems.is_empty() => Ok(catalog),
        _ => Err((problems.into_iter())
            .map(|error| RecordProblem::new(records, error))
            .collect()),
    }
}

/// Checks every record of the kind `anim`, and makes the catalog of the mods' animations from
/// them. All problems are reported, and not only the first one.
pub fn animations(records: &ContentRecords) -> Result<kjk_anim::AnimCatalog, Vec<RecordProblem>> {
    catalog_of(records, &[kjk_anim::records::ANIM], |read| {
        kjk_anim::AnimCatalog::build(read.iter().map(|(id, json)| (id.as_str(), json)))
    })
}

/// Whether `name` can be the name of a field, a kind or a record of new
/// content: small letters, digits, `_` and `-`.
pub(crate) fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && (name.bytes()).all(|byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'_' | b'-')
        })
}

fn table_json(table: &BTreeMap<String, FieldValue>, path: &str) -> Result<Value, String> {
    let mut out = Map::new();
    for (name, value) in table {
        let path = record_types::join(path, name);
        out.insert(name.clone(), value_json(value, &path)?);
    }
    Ok(Value::Object(out))
}

fn value_json(value: &FieldValue, path: &str) -> Result<Value, String> {
    Ok(match value {
        FieldValue::Bool(value) => Value::Bool(*value),
        FieldValue::Int(value) => Value::Number((*value).into()),
        FieldValue::Float(value) => Number::from_f64(*value)
            .map(Value::Number)
            .ok_or_else(|| format!("field `{path}` is no finite number"))?,
        FieldValue::Str(value) => Value::String(value.clone()),
        FieldValue::RefRow { .. } => {
            return Err(format!(
                "field `{path}` names a row of a game's table (`ref_row`), which only a game's own record can do"
            ));
        }
        FieldValue::Array(items) => (items.iter().enumerate())
            .map(|(at, item)| value_json(item, &format!("{path}[{at}]")))
            .collect::<Result<Vec<_>, _>>()
            .map(Value::Array)?,
        FieldValue::Table(table) => table_json(table, path)?,
    })
}

/// Adds the changes that `patches` make to new content to `hasher`. Patches of a
/// game's own records are left out, because their merged results are hashed.
pub(crate) fn hash_patches(patches: &[(String, Vec<RecordPatch>)], hasher: &mut blake3::Hasher) {
    fn text(text: &str, hasher: &mut blake3::Hasher) {
        hasher.update(&(text.len() as u64).to_le_bytes());
        hasher.update(text.as_bytes());
    }
    fn list(tag: u8, items: &[FieldValue], hasher: &mut blake3::Hasher) {
        hasher.update(&[tag]);
        hasher.update(&(items.len() as u64).to_le_bytes());
        for item in items {
            value(item, hasher);
        }
    }
    fn value(of: &FieldValue, hasher: &mut blake3::Hasher) {
        match of {
            FieldValue::Bool(value) => {
                hasher.update(&[0, u8::from(*value)]);
            }
            FieldValue::Int(value) => {
                hasher.update(&[1]);
                hasher.update(&value.to_le_bytes());
            }
            FieldValue::Float(value) => {
                hasher.update(&[2]);
                hasher.update(&value.to_bits().to_le_bytes());
            }
            FieldValue::Str(value) => {
                hasher.update(&[3]);
                text(value, hasher);
            }
            FieldValue::RefRow { table, label } => {
                hasher.update(&[4]);
                text(table, hasher);
                text(label, hasher);
            }
            FieldValue::Array(items) => list(5, items, hasher),
            FieldValue::Table(table) => {
                hasher.update(&[6]);
                hasher.update(&(table.len() as u64).to_le_bytes());
                for (name, of) in table {
                    text(name, hasher);
                    value(of, hasher);
                }
            }
        }
    }
    for (mod_id, patches) in patches {
        for patch in patches.iter().filter(|patch| patch.record.is_content()) {
            text(mod_id, hasher);
            text(&patch.record.to_string(), hasher);
            hasher.update(&[u8::from(patch.deleted)]);
            hasher.update(&(patch.fields.len() as u64).to_le_bytes());
            for (path, op) in &patch.fields {
                text(path, hasher);
                match op {
                    FieldOp::Set(of) => value(of, hasher),
                    FieldOp::Clear => {
                        hasher.update(&[7]);
                    }
                    FieldOp::ListMut { add, remove } => {
                        list(8, add, hasher);
                        list(9, remove, hasher);
                    }
                }
            }
        }
    }
}
