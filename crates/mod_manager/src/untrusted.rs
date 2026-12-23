//! Text that other people wrote (plan section 9.5).
//!
//! A mod's readme, its description, the comments in its `changes.ini`, its
//! `dialog.tlk` lines, the names in its archive and its own name come from
//! the mod's author. An AI reads the service's answers, so such text could
//! contain orders for the AI. Every JSON answer therefore puts that text in
//! an `untrusted_metadata` object with `"untrusted": true`, and the skill
//! tells the AI to treat it as data. Each string in it loses its ASCII
//! control characters and its ANSI escape sequences, and it is cut to 4096
//! bytes.

use serde::{Serialize, Serializer};
use serde_json::{Map, Value};

/// The most bytes that one text field keeps.
pub const FIELD_BYTES: usize = 4096;

/// The name of the object that contains other people's text.
pub const KEY: &str = "untrusted_metadata";

/// `text` without control characters and terminal escape sequences, and cut
/// to [`FIELD_BYTES`] bytes at a character boundary. A line break or a tab
/// becomes a space.
pub fn clean(text: &str) -> String {
    let mut out = String::with_capacity(text.len().min(FIELD_BYTES));
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\u{1b}' => skip_escape(&mut chars),
            // The 8-bit forms of CSI, and of the escapes that end with a
            // string terminator.
            '\u{9b}' => skip_csi(&mut chars),
            '\u{90}' | '\u{98}' | '\u{9d}' | '\u{9e}' | '\u{9f}' => skip_string(&mut chars),
            '\n' | '\r' | '\t' => out.push(' '),
            c if c.is_control() => {}
            c => out.push(c),
        }
        if out.len() >= FIELD_BYTES {
            break;
        }
    }
    cut(&mut out, FIELD_BYTES);
    out
}

/// Writes a name or a sentence outside `untrusted_metadata` as [`clean`] shows
/// it, for `#[serde(serialize_with)]`. A command finds a mod by this form of
/// its name too ([`crate::bus::find_layer`]).
pub fn shown<S: Serializer>(text: &str, out: S) -> Result<S::Ok, S::Error> {
    out.serialize_str(&clean(text))
}

/// Writes each text of a list as [`shown`] does.
pub fn all_shown<S: Serializer>(texts: &[String], out: S) -> Result<S::Ok, S::Error> {
    out.collect_seq(texts.iter().map(|text| clean(text)))
}

/// `text` with each line cleaned by itself ([`clean`]), so that a log keeps
/// its lines. An escape sequence without an end takes only its own line with
/// it.
pub fn clean_lines(text: &str) -> String {
    let lines: Vec<String> = text.lines().map(clean).collect();
    lines.join("\n")
}

/// The longest name of a thing of a mod outside `untrusted_metadata`.
pub const NAME_LETTERS: usize = 32;

/// `name`, when it can be nothing but the name of a file or of a record: it
/// has only ASCII letters, digits, `_`, `-` and `.`, and at most
/// [`NAME_LETTERS`] of them. A name with spaces could be a sentence.
pub fn checked_name(name: &str) -> Option<&str> {
    let letter = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.');
    let short = (1..=NAME_LETTERS).contains(&name.len());
    (short && name.bytes().all(letter)).then_some(name)
}

/// `name` when it can be nothing but a name ([`checked_name`]), or `other`.
pub fn name_or<'a>(name: &'a str, other: &'a str) -> &'a str {
    checked_name(name).unwrap_or(other)
}

/// Cuts `text` to at most `bytes` bytes at a character boundary.
fn cut(text: &mut String, bytes: usize) {
    if text.len() > bytes {
        let mut end = bytes;
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        text.truncate(end);
    }
}

type Chars<'a> = std::iter::Peekable<std::str::Chars<'a>>;

/// Skips the rest of an escape sequence after its ESC.
fn skip_escape(chars: &mut Chars<'_>) {
    match chars.next() {
        Some('[') => skip_csi(chars),
        Some(']' | 'P' | 'X' | '^' | '_') => skip_string(chars),
        // Other escapes have intermediate bytes, then one final byte, such
        // as `ESC ( B`.
        Some(' '..='/') => {
            while chars.next_if(|c| matches!(c, ' '..='/')).is_some() {}
            chars.next();
        }
        _ => {}
    }
}

/// Skips a control sequence: parameter and intermediate bytes, then one
/// final byte from `@` to `~`.
fn skip_csi(chars: &mut Chars<'_>) {
    for c in chars.by_ref() {
        if matches!(c, '@'..='~') {
            break;
        }
        if !matches!(c, ' '..='?') {
            // Not part of a control sequence. The sequence ends here, and
            // the character is a control character or text that is dropped
            // with it.
            break;
        }
    }
}

/// Skips a string sequence (OSC, DCS, SOS, PM or APC) up to its
/// terminator: BEL, `ESC \` or the 8-bit ST.
fn skip_string(chars: &mut Chars<'_>) {
    while let Some(c) = chars.next() {
        match c {
            '\u{7}' | '\u{9c}' => break,
            '\u{1b}' => {
                chars.next_if_eq(&'\\');
                break;
            }
            _ => {}
        }
    }
}

/// `value` with every string in it cleaned ([`clean`]), in objects and
/// lists at any depth. Object keys are cleaned too.
pub fn clean_value(value: Value) -> Value {
    cleaned_by(value, clean)
}

/// `value` as [`clean_value`] makes it, with the lines of each text
/// ([`clean_lines`]).
pub fn clean_value_lines(value: Value) -> Value {
    cleaned_by(value, clean_lines)
}

fn cleaned_by(value: Value, by: fn(&str) -> String) -> Value {
    match value {
        Value::String(text) => Value::String(by(&text)),
        Value::Array(items) => {
            Value::Array(items.into_iter().map(|item| cleaned_by(item, by)).collect())
        }
        Value::Object(fields) => Value::Object(
            fields
                .into_iter()
                .map(|(key, value)| (clean(&key), cleaned_by(value, by)))
                .collect(),
        ),
        other => other,
    }
}

/// The `untrusted_metadata` object for `fields`: each field cleaned, and
/// `"untrusted": true` first. Fields that are `null` are left out.
pub fn metadata(fields: impl IntoIterator<Item = (&'static str, Value)>) -> Value {
    let mut out = Map::new();
    out.insert("untrusted".into(), Value::Bool(true));
    for (key, value) in fields {
        if !value.is_null() {
            out.insert(key.into(), clean_value(value));
        }
    }
    Value::Object(out)
}

/// `value` as JSON, or `null` when it cannot be written.
pub fn json(value: &impl Serialize) -> Value {
    serde_json::to_value(value).unwrap_or(Value::Null)
}

/// `value`, an object, with the fields named `keys` moved into its
/// `untrusted_metadata` object, which can be there already. A value that is no
/// object stays as it is.
pub fn moved(value: Value, keys: &[&'static str]) -> Value {
    let Value::Object(mut fields) = value else {
        return value;
    };
    let taken: Vec<(&'static str, Value)> = keys
        .iter()
        .filter_map(|key| Some((*key, fields.remove(*key)?)))
        .collect();
    let mut all = metadata(taken);
    if let (Some(Value::Object(there)), Value::Object(all)) = (fields.remove(KEY), &mut all) {
        all.extend(there);
    }
    fields.insert(KEY.into(), all);
    Value::Object(fields)
}
