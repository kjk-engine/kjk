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
use std::path::Path;

use fmt_odyssey::text::CodePage;
use fmt_odyssey::tlk::{LENT_FLAG, TEXT_PRESENT, TlkEntry};
use toml_edit::DocumentMut;

use crate::id::RecordId;
use crate::patch::{FieldOp, FieldValue, RecordPatch};
use crate::pkg::ModSource;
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

/// The `text/*.toml` files of the mod at `mod_root` (a mod folder or a
/// packed mod), by their paths inside the mod, sorted by name.
pub fn text_files(mod_root: &Path) -> Result<Vec<String>, String> {
    toml_files(mod_root, "text")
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
            let words = item
                .as_str()
                .ok_or_else(|| format!("{display}: the line `{key}` must be a string"))?;
            if let Some(character) = unwritable(words) {
                let sets_key = |line: &str| {
                    let after = line.trim_start().strip_prefix(key);
                    after.is_some_and(|rest| rest.trim_start().starts_with('='))
                };
                let line = text.lines().position(sets_key);
                let line = line.map_or_else(String::new, |at| format!(" line {}:", at + 1));
                return Err(format!(
                    "{display}:{line} the text `{key}` has the character {character:?}, which no code page of the games can write. Use another character"
                ));
            }
            Ok(TextLine {
                by: by.to_string(),
                key: key.to_string(),
                text: words.to_string(),
            })
        })
        .collect()
}

/// Every line the mod `by` at `mod_root` (a mod folder or a packed mod)
/// adds, sorted by key. A key that two of the mod's text files define is an
/// error.
pub fn mod_text_lines(mod_root: &Path, by: &str) -> Result<Vec<TextLine>, String> {
    mod_text_lines_in(&ModSource::open(mod_root)?, by)
}

/// Every line the mod `by` adds, read from its opened `source`, as
/// [`mod_text_lines`] says.
pub fn mod_text_lines_in(source: &ModSource, by: &str) -> Result<Vec<TextLine>, String> {
    let mut lines: BTreeMap<String, TextLine> = BTreeMap::new();
    for (rel, text) in source.texts("text", ".toml", false)? {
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
/// the code page cannot write is an error. So is a number of `LENT_FLAG`
/// or more, because the talk table reads such a number as a line lent by
/// the other game (`fmt_odyssey::tlk::LENT_FLAG`).
pub fn assign(lines: &[TextLine], first: u32, page: CodePage) -> Result<Vec<TalkLine>, String> {
    lines
        .iter()
        .enumerate()
        .map(|(at, line)| {
            let strref = u32::try_from(at)
                .ok()
                .and_then(|at| first.checked_add(at))
                .filter(|strref| *strref < LENT_FLAG)
                .ok_or_else(|| {
                    format!(
                        "{}: the line `{}` would be line {first} + {at} of the talk table, which holds at most {LENT_FLAG} lines",
                        line.by, line.key
                    )
                })?;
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

/// The numbers of the mods' lines, by mod ID and key.
#[derive(Clone, Debug, Default)]
pub struct LineNumbers(BTreeMap<String, BTreeMap<String, u32>>);

impl LineNumbers {
    pub fn of(lines: &[TalkLine]) -> LineNumbers {
        let mut numbers = LineNumbers::default();
        for line in lines {
            (numbers.0.entry(line.by.clone()).or_default()).insert(line.key.clone(), line.strref);
        }
        numbers
    }

    /// The number of the line `key` of the mod `by`.
    pub fn get(&self, by: &str, key: &str) -> Option<u32> {
        self.0.get(by)?.get(key).copied()
    }
}

/// Where a string stands in a record, which says what a text key there
/// becomes.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Place {
    /// A 2DA cell. A text key becomes the line's number.
    Cell,
    /// A GFF field. A text key becomes a localized string that names the
    /// line (`{ strref = <number> }`).
    Field,
    /// The `strref` of a localized string's table. A text key becomes the
    /// line's number.
    Strref,
    /// The `text` of a localized string's table, which is the text itself.
    /// A text key there is not one.
    Text,
}

/// What `each_text_key` calls with a text key, its mod ID and its key: the
/// line's number, or `None` to leave the key as it is.
type Found<'a> = dyn FnMut(&str, &str, &str) -> Result<Option<u32>, String> + 'a;

/// Calls `found` with each text key of `patch` where a text key may stand,
/// and puts what `found` returns, a line's number, in its place. A text key
/// may stand in a 2DA cell, in a GFF field (also inside a struct or a
/// list), and as the `strref` of a localized string. The `text` of a
/// localized string is never a text key.
fn each_text_key(patch: &mut RecordPatch, found: &mut Found) -> Result<(), String> {
    fn visit(value: &mut FieldValue, place: Place, found: &mut Found) -> Result<(), String> {
        match value {
            FieldValue::Str(text) if place != Place::Text => {
                let Some((id, key)) = text_key(text) else {
                    return Ok(());
                };
                let Some(strref) = found(text, id, key)? else {
                    return Ok(());
                };
                let number = FieldValue::Int(i64::from(strref));
                *value = match place {
                    Place::Field => FieldValue::Table(BTreeMap::from([("strref".into(), number)])),
                    _ => number,
                };
            }
            FieldValue::Table(map)
                if place == Place::Field && crate::db::is_locstring_table(map) =>
            {
                for (name, item) in map.iter_mut() {
                    let place = if name == "strref" {
                        Place::Strref
                    } else {
                        Place::Text
                    };
                    visit(item, place, found)?;
                }
            }
            FieldValue::Table(map) if place == Place::Field => {
                for item in map.values_mut() {
                    visit(item, Place::Field, found)?;
                }
            }
            FieldValue::Array(items) if place == Place::Field => {
                for item in items {
                    visit(item, Place::Field, found)?;
                }
            }
            _ => {}
        }
        Ok(())
    }
    let place = match patch.record {
        RecordId::TwoDa { .. } => Place::Cell,
        RecordId::OverrideGff { .. } | RecordId::ModuleGff { .. } | RecordId::Custom { .. } => {
            Place::Field
        }
    };
    for op in patch.fields.values_mut() {
        match op {
            FieldOp::Set(set) => visit(set, place, found)?,
            FieldOp::ListMut { add, remove } => {
                for item in add.iter_mut().chain(remove.iter_mut()) {
                    visit(item, place, found)?;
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
    let _ = each_text_key(&mut copy, &mut |_, id, key| {
        keys.push((id.to_string(), key.to_string()));
        Ok(None)
    });
    keys
}

/// Replaces each text key in `patch` with the number of its line in
/// `numbers`: in a 2DA cell the number, and in a GFF field a localized
/// string that names the line. A text key that no line has is an error.
pub fn resolve_text_keys(patch: &mut RecordPatch, numbers: &LineNumbers) -> Result<(), String> {
    each_text_key(patch, &mut |text, id, key| {
        numbers.get(id, key).map(Some).ok_or_else(|| {
            format!("the text key `{text}` names a line that no mod's text files define")
        })
    })
}
