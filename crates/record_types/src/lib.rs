//! Typed records of new content.
//!
//! A crate that owns a kind of record, such as the vehicles, writes the record
//! as a Rust type with [`record!`] and [`choice!`]. The macros also write the
//! reader and the schema of the type. An editor, `kjk mod check` and the game
//! thus always agree on what a record may contain.
//!
//! The reader names the field that is wrong by its path, such as
//! `seats.pilot.kind`, and says what it expected there.

use std::collections::BTreeMap;
use std::fmt;

pub use serde_json::Value;
use serde_json::{Map, json};

/// What is wrong with a record, and in which field.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldError {
    /// The path of the field, such as `seats.pilot.kind`. It is empty when the
    /// whole record is meant.
    pub path: String,
    pub says: String,
}

impl FieldError {
    pub fn new(path: impl Into<String>, says: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            says: says.into(),
        }
    }
}

impl fmt::Display for FieldError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.path.is_empty() {
            f.write_str(&self.says)
        } else {
            write!(f, "field `{}`: {}", self.path, self.says)
        }
    }
}

impl std::error::Error for FieldError {}

/// What is wrong with one record of a catalog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogError {
    /// The id of the record.
    pub record: String,
    pub field: FieldError,
}

impl fmt::Display for CatalogError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}, {}", self.record, self.field)
    }
}

impl std::error::Error for CatalogError {}

/// What a field may contain.
#[derive(Debug, Clone, PartialEq)]
pub enum Shape {
    Flag,
    /// A whole number between these two.
    Whole(i64, i64),
    Number,
    Text,
    /// One of these words.
    Choice(&'static [&'static str]),
    /// A list of any length.
    List(Box<Shape>),
    /// A list of this length.
    Fixed(Box<Shape>, usize),
    /// Tables of one shape, each under a name of its own.
    Named(Box<Shape>),
    /// A table with these fields and no others.
    Fields {
        summary: &'static str,
        fields: Vec<FieldShape>,
    },
    /// Either of the two.
    Either(Box<Shape>, Box<Shape>),
    /// A table whose fields another part of the engine knows.
    Open,
}

/// One field of a table.
#[derive(Debug, Clone, PartialEq)]
pub struct FieldShape {
    pub name: &'static str,
    pub summary: &'static str,
    pub shape: Shape,
    pub required: bool,
}

impl Shape {
    /// The shape as a JSON schema, which editors read.
    pub fn json_schema(&self) -> Value {
        match self {
            Self::Flag => json!({ "type": "boolean" }),
            Self::Whole(least, most) => {
                json!({ "type": "integer", "minimum": least, "maximum": most })
            }
            Self::Number => json!({ "type": "number" }),
            Self::Text => json!({ "type": "string" }),
            Self::Choice(words) => json!({ "enum": words }),
            Self::List(item) => json!({ "type": "array", "items": item.json_schema() }),
            Self::Fixed(item, count) => json!({
                "type": "array",
                "items": item.json_schema(),
                "minItems": count,
                "maxItems": count,
            }),
            Self::Named(item) => {
                json!({ "type": "object", "additionalProperties": item.json_schema() })
            }
            Self::Either(one, other) => {
                json!({ "anyOf": [one.json_schema(), other.json_schema()] })
            }
            Self::Open => json!({ "type": "object" }),
            Self::Fields { summary, fields } => {
                let mut properties = Map::new();
                for field in fields {
                    let mut schema = field.shape.json_schema();
                    if let Value::Object(schema) = &mut schema {
                        schema.insert("description".into(), field.summary.into());
                    }
                    properties.insert(field.name.into(), schema);
                }
                let required: Vec<&str> = (fields.iter())
                    .filter(|field| field.required)
                    .map(|field| field.name)
                    .collect();
                json!({
                    "type": "object",
                    "description": summary,
                    "properties": properties,
                    "required": required,
                    "additionalProperties": false,
                })
            }
        }
    }
}

/// A type that is read from a record.
pub trait FromRecord: Sized {
    /// Reads the value at `path`.
    fn read(value: &Value, path: &str) -> Result<Self, FieldError>;

    fn shape() -> Shape;
}

/// The names on the way to the field at `path`, without their quotes ([`join`]).
pub fn names(path: &str) -> Vec<&str> {
    let mut is_quoted = false;
    let parts = path.split(|letter| {
        is_quoted ^= letter == '"';
        letter == '.' && !is_quoted
    });
    parts.map(|name| name.trim_matches('"')).collect()
}

/// The path of the field `name` in the table at `path`. A name that is the id of a record, such as
/// `my.mod:faction/guild`, stands in quotes as in TOML, because the id of a mod can have dots.
pub fn join(path: &str, name: &str) -> String {
    let quoted;
    let name = if name.contains(':') {
        quoted = format!("\"{name}\"");
        &quoted
    } else {
        name
    };
    if path.is_empty() {
        name.to_string()
    } else {
        format!("{path}.{name}")
    }
}

/// What `value` is, for a message.
fn is(value: &Value) -> String {
    match value {
        Value::Null => "nothing".into(),
        Value::Bool(flag) => format!("`{flag}`"),
        Value::Number(number) => format!("`{number}`"),
        Value::String(text) => format!("the text \"{text}\""),
        Value::Array(items) => format!("a list of {}", items.len()),
        Value::Object(_) => "a table".into(),
    }
}

fn expected(what: &str, value: &Value, path: &str) -> FieldError {
    FieldError::new(
        path,
        format!("expected {what}, and the record has {}", is(value)),
    )
}

impl FromRecord for bool {
    fn read(value: &Value, path: &str) -> Result<Self, FieldError> {
        (value.as_bool()).ok_or_else(|| expected("`true` or `false`", value, path))
    }

    fn shape() -> Shape {
        Shape::Flag
    }
}

macro_rules! whole {
    ($($ty:ty)*) => {$(
        impl FromRecord for $ty {
            fn read(value: &Value, path: &str) -> Result<Self, FieldError> {
                (value.as_i64())
                    .and_then(|number| <$ty>::try_from(number).ok())
                    .ok_or_else(|| {
                        let what = format!("a whole number from {} to {}", <$ty>::MIN, <$ty>::MAX);
                        expected(&what, value, path)
                    })
            }

            fn shape() -> Shape {
                Shape::Whole(i64::from(<$ty>::MIN), i64::from(<$ty>::MAX))
            }
        }
    )*};
}

whole!(u8 u16 u32 i16 i32);

/// A whole number of any size, such as a place in a galaxy in kilometres.
impl FromRecord for i64 {
    fn read(value: &Value, path: &str) -> Result<Self, FieldError> {
        (value.as_i64()).ok_or_else(|| expected("a whole number", value, path))
    }

    fn shape() -> Shape {
        Shape::Whole(i64::MIN, i64::MAX)
    }
}

impl FromRecord for f32 {
    fn read(value: &Value, path: &str) -> Result<Self, FieldError> {
        (value.as_f64())
            .map(|number| number as f32)
            .filter(|number| number.is_finite())
            .ok_or_else(|| expected("a number", value, path))
    }

    fn shape() -> Shape {
        Shape::Number
    }
}

/// A number that has to be exact over a long way, such as the size of an orbit.
impl FromRecord for f64 {
    fn read(value: &Value, path: &str) -> Result<Self, FieldError> {
        (value.as_f64())
            .filter(|number| number.is_finite())
            .ok_or_else(|| expected("a number", value, path))
    }

    fn shape() -> Shape {
        Shape::Number
    }
}

impl FromRecord for String {
    fn read(value: &Value, path: &str) -> Result<Self, FieldError> {
        (value.as_str())
            .map(str::to_string)
            .ok_or_else(|| expected("a text", value, path))
    }

    fn shape() -> Shape {
        Shape::Text
    }
}

impl<T: FromRecord> FromRecord for Option<T> {
    fn read(value: &Value, path: &str) -> Result<Self, FieldError> {
        T::read(value, path).map(Some)
    }

    fn shape() -> Shape {
        T::shape()
    }
}

impl<T: FromRecord> FromRecord for Vec<T> {
    fn read(value: &Value, path: &str) -> Result<Self, FieldError> {
        let list = (value.as_array()).ok_or_else(|| expected("a list", value, path))?;
        (list.iter().enumerate())
            .map(|(at, item)| T::read(item, &format!("{path}[{at}]")))
            .collect()
    }

    fn shape() -> Shape {
        Shape::List(Box::new(T::shape()))
    }
}

impl<T: FromRecord, const N: usize> FromRecord for [T; N] {
    fn read(value: &Value, path: &str) -> Result<Self, FieldError> {
        let list = Vec::<T>::read(value, path)?;
        let count = list.len();
        <[T; N]>::try_from(list).map_err(|_| {
            FieldError::new(
                path,
                format!("expected a list of {N}, and the record has a list of {count}"),
            )
        })
    }

    fn shape() -> Shape {
        Shape::Fixed(Box::new(T::shape()), N)
    }
}

impl<T: FromRecord> FromRecord for BTreeMap<String, T> {
    fn read(value: &Value, path: &str) -> Result<Self, FieldError> {
        let table = (value.as_object()).ok_or_else(|| expected("a table", value, path))?;
        (table.iter())
            .map(|(name, item)| Ok((name.clone(), T::read(item, &join(path, name))?)))
            .collect()
    }

    fn shape() -> Shape {
        Shape::Named(Box::new(T::shape()))
    }
}

/// A table whose fields another part of the engine checks. The numbers of a
/// handling record are an example, because the handling model knows them.
impl FromRecord for Map<String, Value> {
    fn read(value: &Value, path: &str) -> Result<Self, FieldError> {
        (value.as_object().cloned()).ok_or_else(|| expected("a table", value, path))
    }

    fn shape() -> Shape {
        Shape::Open
    }
}

/// A text that the player reads: the text itself, or a line of a game's talk
/// table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShownText {
    Text(String),
    /// The number of the line.
    Line(u32),
}

impl Default for ShownText {
    fn default() -> Self {
        Self::Text(String::new())
    }
}

impl FromRecord for ShownText {
    fn read(value: &Value, path: &str) -> Result<Self, FieldError> {
        match value {
            Value::String(text) => Ok(Self::Text(text.clone())),
            Value::Object(table) if table.len() == 1 && table.contains_key("strref") => {
                u32::read(&table["strref"], &join(path, "strref")).map(Self::Line)
            }
            other => Err(expected("a text or `{ strref = <number> }`", other, path)),
        }
    }

    fn shape() -> Shape {
        Shape::Either(
            Box::new(Shape::Text),
            Box::new(Shape::Fields {
                summary: "A line of the game's talk table.",
                fields: vec![FieldShape {
                    name: "strref",
                    summary: "The number of the line.",
                    shape: u32::shape(),
                    required: true,
                }],
            }),
        )
    }
}

/// Refuses a field of the table at `path` that is not in `known`. The message
/// names the field that was probably meant.
pub fn only(table: &Map<String, Value>, known: &[&str], path: &str) -> Result<(), FieldError> {
    let Some(name) = (table.keys()).find(|name| !known.contains(&name.as_str())) else {
        return Ok(());
    };
    let near = (known.iter())
        .map(|known| (distance(name, known), *known))
        .min()
        .filter(|(steps, known)| *steps <= 1 + known.len() / 4);
    let hint = match near {
        Some((_, known)) => format!("Did you mean `{known}`?"),
        None => format!("The fields here are {}.", listed(known)),
    };
    Err(FieldError::new(
        join(path, name),
        format!("there is no such field. {hint}"),
    ))
}

/// The words of a list, as a sentence has them.
pub fn listed(words: &[&str]) -> String {
    let words: Vec<String> = words.iter().map(|word| format!("`{word}`")).collect();
    match words.split_last() {
        Some((last, before)) if !before.is_empty() => format!("{} and {last}", before.join(", ")),
        Some((last, _)) => last.clone(),
        None => "none".into(),
    }
}

/// How many letters to change, add or leave out to make `b` of `a`.
fn distance(a: &str, b: &str) -> usize {
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.bytes().enumerate() {
        let mut before = row[0];
        row[0] = i + 1;
        for (j, y) in b.bytes().enumerate() {
            let change = before + usize::from(x != y);
            before = row[j + 1];
            row[j + 1] = change.min(before + 1).min(row[j] + 1);
        }
    }
    row[b.len()]
}

/// Reads one field of a table for [`record!`].
pub fn field<T: FromRecord>(
    table: &Map<String, Value>,
    name: &str,
    path: &str,
    default: Option<fn() -> T>,
) -> Result<T, FieldError> {
    match (table.get(name), default) {
        (Some(value), _) => T::read(value, &join(path, name)),
        (None, Some(default)) => Ok(default()),
        (None, None) => Err(FieldError::new(
            join(path, name),
            "the record needs this field",
        )),
    }
}

/// The table at `path`, for [`record!`].
pub fn table<'a>(value: &'a Value, path: &str) -> Result<&'a Map<String, Value>, FieldError> {
    value
        .as_object()
        .ok_or_else(|| expected("a table", value, path))
}

/// Refuses a word that is not in `words`, for [`choice!`].
pub fn word(
    value: &Value,
    words: &'static [&'static str],
    path: &str,
) -> Result<usize, FieldError> {
    let found = (value.as_str()).and_then(|text| words.iter().position(|word| *word == text));
    found.ok_or_else(|| expected(&format!("one of {}", listed(words)), value, path))
}

/// Writes a table of a record as a struct, with its reader and its schema. A
/// field with a default can be left out of the record.
///
/// ```
/// record_types::record! {
///     /// Where a gun is.
///     pub struct Mount {
///         /// Metres from the middle of the vehicle.
///         at: [f32; 3],
///         /// How large a gun fits, from 1 to 5.
///         size: u8 = 1,
///     }
/// }
/// ```
#[macro_export]
macro_rules! record {
    ($(#[doc = $summary:literal])+ pub struct $name:ident {
        $($(#[doc = $about:literal])+ $field:ident: $ty:ty $(= $default:expr)?,)*
    }) => {
        $(#[doc = $summary])+
        #[derive(Debug, Clone, PartialEq)]
        pub struct $name {
            $($(#[doc = $about])+ pub $field: $ty,)*
        }

        impl $crate::FromRecord for $name {
            fn read(value: &$crate::Value, path: &str) -> Result<Self, $crate::FieldError> {
                let table = $crate::table(value, path)?;
                $crate::only(table, &[$(stringify!($field)),*], path)?;
                Ok(Self {
                    $($field: $crate::field::<$ty>(
                        table,
                        stringify!($field),
                        path,
                        $crate::record!(@default $($default)?),
                    )?,)*
                })
            }

            fn shape() -> $crate::Shape {
                $crate::Shape::Fields {
                    summary: concat!($($summary),+).trim_ascii_start(),
                    fields: vec![$($crate::FieldShape {
                        name: stringify!($field),
                        summary: concat!($($about),+).trim_ascii_start(),
                        shape: <$ty as $crate::FromRecord>::shape(),
                        required: $crate::record!(@required $($default)?),
                    },)*],
                }
            }
        }
    };
    (@default) => { None };
    (@default $default:expr) => { Some(|| $default) };
    (@required) => { true };
    (@required $default:expr) => { false };
}

/// Writes the words that a field can have as an enum, with its reader and its
/// schema.
#[macro_export]
macro_rules! choice {
    ($(#[$meta:meta])+ pub enum $name:ident {
        $($(#[$about:meta])* $variant:ident = $word:literal,)+
    }) => {
        $(#[$meta])+
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub enum $name {
            $($(#[$about])* $variant,)+
        }

        impl $name {
            pub const ALL: &'static [Self] = &[$(Self::$variant),+];
            pub const WORDS: &'static [&'static str] = &[$($word),+];

            /// The word that a record has.
            pub const fn word(self) -> &'static str {
                Self::WORDS[self as usize]
            }
        }

        impl $crate::FromRecord for $name {
            fn read(value: &$crate::Value, path: &str) -> Result<Self, $crate::FieldError> {
                $crate::word(value, Self::WORDS, path).map(|at| Self::ALL[at])
            }

            fn shape() -> $crate::Shape {
                $crate::Shape::Choice(Self::WORDS)
            }
        }
    };
}
