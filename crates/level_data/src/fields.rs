//! Reading, writing, checking and hashing the values of the level files.

use toml_edit::{Array, ArrayOfTables, DocumentMut, Item, Table, Value};

/// The fields of one TOML table. Every error names what the table holds,
/// such as `the box "ledge-1"`.
pub(crate) struct Fields<'a> {
    table: &'a Table,
    owner: String,
}

impl<'a> Fields<'a> {
    pub(crate) fn new(table: &'a Table, owner: impl Into<String>) -> Self {
        Fields {
            table,
            owner: owner.into(),
        }
    }

    /// Refuses a field that is not in `known`, so that a misspelt field is
    /// never dropped without a word.
    pub(crate) fn only(&self, known: &[&str]) -> Result<(), String> {
        match self.table.iter().find(|(key, _)| !known.contains(key)) {
            Some((key, _)) => Err(format!("{} has the unknown field {key:?}", self.owner)),
            None => Ok(()),
        }
    }

    fn bad(&self, key: &str, what: &str) -> String {
        format!("{}: its {key} {what}", self.owner)
    }

    fn required<T>(&self, key: &str, value: Option<T>) -> Result<T, String> {
        value.ok_or_else(|| format!("{} has no {key}", self.owner))
    }

    pub(crate) fn opt_text(&self, key: &str) -> Result<Option<String>, String> {
        self.table
            .get(key)
            .map(|item| {
                item.as_str()
                    .map(str::to_string)
                    .ok_or_else(|| self.bad(key, "is not text"))
            })
            .transpose()
    }

    pub(crate) fn text(&self, key: &str) -> Result<String, String> {
        self.required(key, self.opt_text(key)?)
    }

    pub(crate) fn opt_texts(&self, key: &str) -> Result<Vec<String>, String> {
        let Some(item) = self.table.get(key) else {
            return Ok(Vec::new());
        };
        let wrong = || self.bad(key, "is not a list of texts");
        let list = item.as_array().ok_or_else(wrong)?;
        list.iter()
            .map(|value| value.as_str().map(str::to_string).ok_or_else(wrong))
            .collect()
    }

    pub(crate) fn opt_number(&self, key: &str) -> Result<Option<f32>, String> {
        self.table
            .get(key)
            .map(|item| {
                item.as_value()
                    .and_then(number)
                    .ok_or_else(|| self.bad(key, "is not a number"))
            })
            .transpose()
    }

    pub(crate) fn number(&self, key: &str) -> Result<f32, String> {
        self.required(key, self.opt_number(key)?)
    }

    pub(crate) fn opt_numbers<const N: usize>(
        &self,
        key: &str,
    ) -> Result<Option<[f32; N]>, String> {
        self.table
            .get(key)
            .map(|item| {
                item.as_value()
                    .and_then(numbers)
                    .ok_or_else(|| self.bad(key, &format!("is not {N} numbers")))
            })
            .transpose()
    }

    pub(crate) fn numbers<const N: usize>(&self, key: &str) -> Result<[f32; N], String> {
        self.required(key, self.opt_numbers(key)?)
    }

    pub(crate) fn opt_flag(&self, key: &str) -> Result<Option<bool>, String> {
        self.table
            .get(key)
            .map(|item| {
                item.as_bool()
                    .ok_or_else(|| self.bad(key, "is not true or false"))
            })
            .transpose()
    }

    pub(crate) fn flag(&self, key: &str) -> Result<bool, String> {
        self.required(key, self.opt_flag(key)?)
    }

    /// A list of points of three numbers each.
    pub(crate) fn points(&self, key: &str) -> Result<Vec<[f32; 3]>, String> {
        let wrong = || self.bad(key, "is not a list of points of three numbers");
        let item = self.required(key, self.table.get(key))?;
        let list = item.as_array().ok_or_else(wrong)?;
        list.iter()
            .map(|value| numbers(value).ok_or_else(wrong))
            .collect()
    }

    /// The table of a sub-table field, if the table has one.
    pub(crate) fn opt_table(&self, key: &str) -> Result<Option<&'a Table>, String> {
        self.table
            .get(key)
            .map(|item| {
                item.as_table()
                    .ok_or_else(|| self.bad(key, "is not a table"))
            })
            .transpose()
    }
}

/// A TOML number as an `f32`. Integers count as numbers.
fn number(value: &Value) -> Option<f32> {
    value
        .as_float()
        .or_else(|| value.as_integer().map(|whole| whole as f64))
        .map(|wide| wide as f32)
}

/// A TOML array of exactly `N` numbers.
fn numbers<const N: usize>(value: &Value) -> Option<[f32; N]> {
    let list = value.as_array()?;
    let read: Vec<f32> = list.iter().map(number).collect::<Option<_>>()?;
    read.try_into().ok()
}

/// The `[[key]]` tables of a document, in the file's order.
pub(crate) fn tables<'a>(document: &'a DocumentMut, key: &str) -> Result<Vec<&'a Table>, String> {
    match document.get(key) {
        None => Ok(Vec::new()),
        Some(item) => item
            .as_array_of_tables()
            .map(|tables| tables.iter().collect())
            .ok_or_else(|| format!("{key} must be written as [[{key}]] tables")),
    }
}

/// Reads `text` as a TOML document whose `schema_version` is 1.
pub(crate) fn document(text: &str) -> Result<DocumentMut, String> {
    let document: DocumentMut = text
        .parse()
        .map_err(|error| format!("the file is not valid TOML: {error}"))?;
    match document.get("schema_version").and_then(Item::as_integer) {
        Some(crate::SCHEMA_VERSION) => Ok(document),
        Some(other) => Err(format!(
            "the file has schema_version = {other}, and this kjk reads only {}",
            crate::SCHEMA_VERSION
        )),
        None => Err("the file has no schema_version = 1".to_string()),
    }
}

/// A new document that starts with `schema_version = 1`.
pub(crate) fn new_document() -> DocumentMut {
    let mut document = DocumentMut::new();
    document.insert("schema_version", toml_edit::value(crate::SCHEMA_VERSION));
    document
}

/// `number` as a TOML value that reads back to the same `f32`. The shortest
/// text of the `f32` is written, so `0.1` stays `0.1`.
pub(crate) fn float(number: f32) -> Value {
    let shortest = format!("{number:?}").parse().unwrap_or(f64::from(number));
    Value::from(shortest)
}

/// `numbers` as a TOML array of values that read back the same.
pub(crate) fn floats(numbers: &[f32]) -> Value {
    Value::Array(
        numbers
            .iter()
            .map(|number| float(*number))
            .collect::<Array>(),
    )
}

/// A table to write, filled field by field.
#[derive(Default)]
pub(crate) struct Out(pub(crate) Table);

impl Out {
    pub(crate) fn text(mut self, key: &str, text: &str) -> Self {
        self.0.insert(key, toml_edit::value(text));
        self
    }

    pub(crate) fn number(mut self, key: &str, number: f32) -> Self {
        self.0.insert(key, Item::Value(float(number)));
        self
    }

    pub(crate) fn numbers(mut self, key: &str, numbers: &[f32]) -> Self {
        self.0.insert(key, Item::Value(floats(numbers)));
        self
    }

    pub(crate) fn flag(mut self, key: &str, flag: bool) -> Self {
        self.0.insert(key, toml_edit::value(flag));
        self
    }

    /// Writes the field only when `when` holds.
    pub(crate) fn some(self, when: bool, write: impl FnOnce(Self) -> Self) -> Self {
        if when { write(self) } else { self }
    }
}

/// Adds `tables` to `document` as `[[key]]` tables, when there are any.
pub(crate) fn push_tables(
    document: &mut DocumentMut,
    key: &str,
    tables: impl IntoIterator<Item = Table>,
) {
    let mut list = ArrayOfTables::new();
    for table in tables {
        list.push(table);
    }
    if !list.is_empty() {
        document.insert(key, Item::ArrayOfTables(list));
    }
}

/// Refuses a number that is not finite. `owner` names what holds it.
pub(crate) fn finite(owner: &str, key: &str, numbers: &[f32]) -> Result<(), String> {
    match numbers.iter().all(|number| number.is_finite()) {
        true => Ok(()),
        false => Err(format!("{owner}: its {key} must be a finite number")),
    }
}

/// Refuses a number outside `low..=high`.
pub(crate) fn within(
    owner: &str,
    key: &str,
    number: f32,
    (low, high): (f32, f32),
) -> Result<(), String> {
    match (low..=high).contains(&number) {
        true => Ok(()),
        false => Err(format!(
            "{owner}: its {key} is {number}, and it must be from {low} to {high}"
        )),
    }
}

/// The longest name an entry may have, in bytes.
pub const LONGEST_NAME: usize = 64;

/// Refuses an empty name, a name longer than [`LONGEST_NAME`] bytes, and a
/// name with a control character.
pub(crate) fn check_name(what: &str, name: &str) -> Result<(), String> {
    if name.trim().is_empty() {
        return Err(format!("a {what} has an empty name"));
    }
    if name.len() > LONGEST_NAME || name.chars().any(char::is_control) {
        return Err(format!(
            "the {what} {name:?} has a name longer than {LONGEST_NAME} bytes or with a control character"
        ));
    }
    Ok(())
}

/// The longest name of a resource of the games.
pub const RESREF_LEN: usize = 16;

/// Refuses a resource name that is empty, longer than 16 characters, or
/// has a character other than a lowercase letter, a digit or `_`.
pub(crate) fn check_resref(
    owner: &str,
    key: &str,
    name: &str,
    longest: usize,
) -> Result<(), String> {
    let fits = !name.is_empty()
        && name.len() <= longest
        && name
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_');
    match fits {
        true => Ok(()),
        false => Err(format!(
            "{owner}: its {key} {name:?} must be 1 to {longest} lowercase letters, digits or underscores"
        )),
    }
}

/// A BLAKE3 digest of fields, written in a fixed form. Every text has its
/// length first, and every number is hashed by its bits, with `-0.0`
/// counted as `0.0`.
pub(crate) struct Digest(blake3::Hasher);

impl Digest {
    /// A digest whose input starts with the domain tag `domain`.
    pub(crate) fn new(domain: &str) -> Self {
        let mut hasher = blake3::Hasher::new();
        hasher.update(domain.as_bytes());
        hasher.update(&[0]);
        Digest(hasher)
    }

    pub(crate) fn text(&mut self, text: &str) -> &mut Self {
        self.count(text.len());
        self.0.update(text.as_bytes());
        self
    }

    pub(crate) fn number(&mut self, number: f32) -> &mut Self {
        let number = if number == 0.0 { 0.0 } else { number };
        self.0.update(&number.to_bits().to_le_bytes());
        self
    }

    pub(crate) fn numbers(&mut self, numbers: &[f32]) -> &mut Self {
        for number in numbers {
            self.number(*number);
        }
        self
    }

    pub(crate) fn flag(&mut self, flag: bool) -> &mut Self {
        self.0.update(&[u8::from(flag)]);
        self
    }

    pub(crate) fn count(&mut self, count: usize) -> &mut Self {
        self.0.update(&(count as u64).to_le_bytes());
        self
    }

    pub(crate) fn finish(&self) -> [u8; 32] {
        *self.0.finalize().as_bytes()
    }
}
