//! A Tier-1 mod's talk-table lines (`text/*.toml`) and the text keys that
//! name them in records.
//!
//! A text file lists lines under keys of the mod's own:
//!
//! ```toml
//! [lines]
//! name = "Force Bleed"
//! description = "The Force tears open the target's wounds."
//! ```
//!
//! A record field names a line by its text key, `"@<mod id>.<key>"`, for
//! example `name = "@sith-bleed.name"`. When the profile is loaded, the
//! lines are appended to the talk table after its own lines. The mods'
//! lines are numbered in load order, and the lines of one mod in the order
//! of their keys. Each text key in a record becomes the number of its line.
//! The text is stored as bytes in the talk table's code page.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use fmt_odyssey::text::CodePage;
use fmt_odyssey::tlk::{TEXT_PRESENT, TlkEntry};
use toml_edit::DocumentMut;

use crate::patch::{FieldOp, FieldValue, RecordPatch};
use crate::powers::toml_files;

/// One line a mod adds to the talk table, as its text file writes it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextLine {
    /// The ID of the mod that adds it.
    pub by: String,
    pub key: String,
    pub text: String,
}

/// A mod's line with the number it got in the talk table and its text as
/// bytes in the talk table's code page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TalkLine {
    pub by: String,
    pub key: String,
    pub strref: u32,
    pub text: Vec<u8>,
}

impl TalkLine {
    /// The line as a talk-table entry with text and no sound.
    pub fn entry(&self) -> TlkEntry {
        TlkEntry {
            flags: TEXT_PRESENT,
            sound: String::new(),
            volume_variance: 0,
            pitch_variance: 0,
            text: self.text.clone(),
            sound_length: 0,
        }
    }
}

/// Whether `key` is a text key's own part: lower-case letters, digits and
/// `_`.
pub fn valid_key(key: &str) -> bool {
    !key.is_empty()
        && key
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

/// The mod ID and the key that `value` names, when it is a text key
/// `"@<mod id>.<key>"`. Any other string is a plain value.
pub fn text_key(value: &str) -> Option<(&str, &str)> {
    let (id, key) = value.strip_prefix('@')?.rsplit_once('.')?;
    let id_valid = crate::validate_mod_id(id).is_ok_and(|valid| valid == id);
    (id_valid && valid_key(key)).then_some((id, key))
}

/// The `text/*.toml` files of the mod folder `mod_dir`, as `(relative
/// path, full path)` pairs sorted by name.
pub fn text_files(mod_dir: &Path) -> Result<Vec<(String, PathBuf)>, String> {
    toml_files(mod_dir, "text")
}

/// The lines of one text file's TOML, added by the mod `by`. `display`
/// names the file in errors.
pub fn parse_text_toml(text: &str, display: &str, by: &str) -> Result<Vec<TextLine>, String> {
    let doc: DocumentMut = text
        .parse()
        .map_err(|err| format!("{display}: invalid TOML: {err}"))?;
    if let Some((key, _)) = doc.iter().find(|(key, _)| *key != "lines") {
        return Err(format!(
            "{display}: unknown top-level key `{key}`. Only the table `[lines]` is allowed"
        ));
    }
    let Some(lines) = doc.get("lines") else {
        return Ok(Vec::new());
    };
    let lines = lines
        .as_table_like()
        .ok_or_else(|| format!("{display}: `lines` must be a table of keys and texts"))?;
    lines
        .iter()
        .map(|(key, item)| {
            if !valid_key(key) {
                return Err(format!(
                    "{display}: the key `{key}` must be made of lower-case letters, digits and `_`"
                ));
            }
            let text = item
                .as_str()
                .ok_or_else(|| format!("{display}: the line `{key}` must be a string"))?;
            if let Some(character) = unwritable(text) {
                return Err(format!(
                    "{display}: the line `{key}` has the character {character:?}, which no code page of the games can write"
                ));
            }
            Ok(TextLine {
                by: by.to_string(),
                key: key.to_string(),
                text: text.to_string(),
            })
        })
        .collect()
}

/// Every line the mod `by` in `mod_dir` adds, sorted by key. A key that two
/// of the mod's text files define is an error.
pub fn mod_text_lines(mod_dir: &Path, by: &str) -> Result<Vec<TextLine>, String> {
    let mut lines: BTreeMap<String, TextLine> = BTreeMap::new();
    for (rel, full) in text_files(mod_dir)? {
        let text = fs::read_to_string(&full)
            .map_err(|err| format!("reading {}: {err}", full.display()))?;
        for line in parse_text_toml(&text, &format!("{by}/{rel}"), by)? {
            if lines.contains_key(&line.key) {
                return Err(format!(
                    "{by}/{rel}: the key `{}` is defined twice in the mod's text files",
                    line.key
                ));
            }
            lines.insert(line.key.clone(), line);
        }
    }
    Ok(lines.into_values().collect())
}

/// The first character of `text` that neither of the games' code pages
/// (Windows-1252 and Windows-1251) can write.
pub fn unwritable(text: &str) -> Option<char> {
    text.chars().find(|&character| {
        [CodePage::Western, CodePage::Cyrillic]
            .iter()
            .all(|page| page.byte(character).is_none())
    })
}

/// Numbers `lines`, given in load order and by key within each mod, from
/// `first` on, and writes each text in the code page `page`. A character
/// the code page cannot write is an error.
pub fn assign(lines: &[TextLine], first: u32, page: CodePage) -> Result<Vec<TalkLine>, String> {
    lines
        .iter()
        .zip(first..)
        .map(|(line, strref)| {
            let text = line
                .text
                .chars()
                .map(|character| {
                    page.byte(character).ok_or_else(|| {
                        format!(
                            "{}: the line `{}` has the character {character:?}, which the game's talk table cannot write",
                            line.by, line.key
                        )
                    })
                })
                .collect::<Result<Vec<u8>, String>>()?;
            Ok(TalkLine {
                by: line.by.clone(),
                key: line.key.clone(),
                strref,
                text,
            })
        })
        .collect()
}

/// Calls `found` with each string value of `patch` and replaces the value
/// with the number `found` returns, if it returns one.
fn each_string(
    patch: &mut RecordPatch,
    found: &mut dyn FnMut(&str) -> Result<Option<i64>, String>,
) -> Result<(), String> {
    fn visit(
        value: &mut FieldValue,
        found: &mut dyn FnMut(&str) -> Result<Option<i64>, String>,
    ) -> Result<(), String> {
        match value {
            FieldValue::Str(text) => {
                if let Some(number) = found(text)? {
                    *value = FieldValue::Int(number);
                }
            }
            FieldValue::Array(items) => {
                for item in items {
                    visit(item, found)?;
                }
            }
            FieldValue::Table(map) => {
                for item in map.values_mut() {
                    visit(item, found)?;
                }
            }
            FieldValue::Bool(_)
            | FieldValue::Int(_)
            | FieldValue::Float(_)
            | FieldValue::RefRow { .. } => {}
        }
        Ok(())
    }
    for op in patch.fields.values_mut() {
        match op {
            FieldOp::Set(set) => visit(set, found)?,
            FieldOp::ListMut { add, remove } => {
                for item in add.iter_mut().chain(remove.iter_mut()) {
                    visit(item, found)?;
                }
            }
            FieldOp::Clear => {}
        }
    }
    Ok(())
}

/// The text keys that `patch` names, as (mod ID, key) pairs.
pub fn patch_text_keys(patch: &RecordPatch) -> Vec<(String, String)> {
    let mut keys = Vec::new();
    let mut copy = patch.clone();
    let _ = each_string(&mut copy, &mut |text| {
        if let Some((id, key)) = text_key(text) {
            keys.push((id.to_string(), key.to_string()));
        }
        Ok(None)
    });
    keys
}

/// Replaces each text key in `patch` with the number of its line in
/// `lines`. A text key that no line has is an error.
pub fn resolve_text_keys(patch: &mut RecordPatch, lines: &[TalkLine]) -> Result<(), String> {
    each_string(patch, &mut |text| {
        let Some((id, key)) = text_key(text) else {
            return Ok(None);
        };
        lines
            .iter()
            .find(|line| line.by == id && line.key == key)
            .map(|line| Some(i64::from(line.strref)))
            .ok_or_else(|| {
                format!("the text key `{text}` names a line that no mod's text files define")
            })
    })
}
