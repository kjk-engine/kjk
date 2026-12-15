//! Building synthetic GFF trees for the tests of the vanilla save import:
//! the reader's (`vanilla_save_reader`) and the translator's
//! (`vanilla_save_import`). Every save they build is synthetic, so no
//! player's data is in the repository.

// Each test file uses its own part of these helpers.
#![allow(dead_code)]

use fmt_odyssey::ResType;
use fmt_odyssey::erf::{self, ErfKind};
use fmt_odyssey::gff::{Gff, GffField, GffStruct, GffValue, LocString};
use fmt_odyssey::save::{self, VanillaSave};

pub type Fields = Vec<(&'static str, GffValue)>;

pub fn text(value: &str) -> GffValue {
    GffValue::String(value.as_bytes().to_vec())
}

pub fn resref(value: &str) -> GffValue {
    GffValue::ResRef(value.as_bytes().to_vec())
}

pub fn float(value: f32) -> GffValue {
    GffValue::Float(value.to_bits())
}

pub fn name(value: &str) -> GffValue {
    GffValue::LocString(LocString {
        strref: u32::MAX,
        strings: vec![(0, value.as_bytes().to_vec())],
    })
}

pub fn node(id: u32, fields: Fields) -> GffStruct {
    GffStruct {
        id,
        fields: fields
            .into_iter()
            .map(|(label, value)| GffField {
                label: label.as_bytes().to_vec(),
                value,
            })
            .collect(),
    }
}

pub fn list(items: Vec<GffStruct>) -> GffValue {
    GffValue::List(items)
}

pub fn child(id: u32, fields: Fields) -> GffValue {
    GffValue::Struct(Box::new(node(id, fields)))
}

pub fn gff(kind: &[u8; 4], fields: Fields) -> Vec<u8> {
    Gff {
        file_type: *kind,
        root: node(u32::MAX, fields),
    }
    .write()
}

/// A `SWVarTable` with these boolean words and numbers.
pub fn var_table(words: &[u32], numbers: &[u8]) -> (&'static str, GffValue) {
    let words = words
        .iter()
        .map(|&word| node(0, vec![("Variable", GffValue::Dword(word))]));
    let numbers = numbers
        .iter()
        .map(|&number| node(0, vec![("Variable", GffValue::Byte(number))]));
    (
        "SWVarTable",
        child(
            0,
            vec![
                ("BitArray", list(words.collect())),
                ("ByteArray", list(numbers.collect())),
            ],
        ),
    )
}

/// 24 bytes for each location (a position and a direction), with room for
/// 100.
pub fn locations(places: &[[f32; 6]]) -> Vec<u8> {
    let mut bytes = vec![0u8; 2400];
    for (index, place) in places.iter().enumerate() {
        for (k, value) in place.iter().enumerate() {
            let at = index * 24 + k * 4;
            bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
        }
    }
    bytes
}

/// A catalog list of `Name` entries, such as `CatBoolean`.
pub fn catalog(names: &[&str]) -> GffValue {
    list(
        names
            .iter()
            .map(|name| node(0, vec![("Name", text(name))]))
            .collect(),
    )
}

pub type Entries = Vec<(String, ResType, Vec<u8>)>;

pub fn entry(name: &str, restype: ResType, bytes: Vec<u8>) -> (String, ResType, Vec<u8>) {
    (name.to_string(), restype, bytes)
}

pub fn utc(fields: Fields) -> Vec<u8> {
    gff(b"UTC ", fields)
}

/// A TGA picture of these sizes, 32 bits a pixel.
pub fn tga(width: u16, height: u16) -> Vec<u8> {
    let mut bytes = vec![0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0];
    bytes.extend_from_slice(&width.to_le_bytes());
    bytes.extend_from_slice(&height.to_le_bytes());
    bytes.extend_from_slice(&[32, 8]);
    for pixel in 0..u32::from(width) * u32::from(height) {
        bytes.extend_from_slice(&[pixel as u8, 0x20, 0x40, 0xff]);
    }
    bytes
}

/// A synthetic save: its loose files and the entries of its
/// `SAVEGAME.sav`.
pub struct Synthetic {
    pub files: Vec<(String, Vec<u8>)>,
    pub game_kind: ErfKind,
    /// `SAVEGAME.sav`'s entries. A module's archive is its own entries.
    pub game: Vec<(String, ResType, Inner)>,
}

pub enum Inner {
    Bytes(Vec<u8>),
    Module(ErfKind, Entries),
}

impl Synthetic {
    pub fn game_bytes(&self) -> Vec<u8> {
        let entries: Entries = self
            .game
            .iter()
            .map(|(name, restype, inner)| {
                let bytes = match inner {
                    Inner::Bytes(bytes) => bytes.clone(),
                    Inner::Module(kind, entries) => {
                        erf::write(*kind, entries).expect("a module archive writes")
                    }
                };
                (name.clone(), *restype, bytes)
            })
            .collect();
        erf::write(self.game_kind, &entries).expect("SAVEGAME.sav writes")
    }

    pub fn all_files(&self) -> Vec<(String, Vec<u8>)> {
        let mut files = self.files.clone();
        files.push(("SAVEGAME.sav".into(), self.game_bytes()));
        files
    }

    pub fn read(&self) -> VanillaSave {
        save::read_files("000001 - Game0", self.all_files())
    }

    pub fn file(&mut self, name: &str) -> &mut Vec<u8> {
        &mut self
            .files
            .iter_mut()
            .find(|(file, _)| file == name)
            .unwrap_or_else(|| panic!("the synthetic save has {name}"))
            .1
    }

    pub fn inner(&mut self, name: &str) -> &mut Inner {
        &mut self
            .game
            .iter_mut()
            .find(|(entry, _, _)| entry == name)
            .unwrap_or_else(|| panic!("SAVEGAME.sav has {name}"))
            .2
    }

    /// Cuts module `name`'s archive in half, so it no longer reads.
    pub fn break_archive(&mut self, name: &str) {
        let inner = self.inner(name);
        if let Inner::Module(kind, entries) = inner {
            *inner = Inner::Bytes(erf::write(*kind, entries).expect("a module archive writes"));
        }
        cut(self.inner_bytes(name));
    }

    pub fn inner_bytes(&mut self, name: &str) -> &mut Vec<u8> {
        match self.inner(name) {
            Inner::Bytes(bytes) => bytes,
            Inner::Module(..) => panic!("{name} is a module's archive"),
        }
    }

    pub fn module_entry(&mut self, module: &str, entry: &str) -> &mut Vec<u8> {
        match self.inner(module) {
            Inner::Module(_, entries) => {
                &mut entries
                    .iter_mut()
                    .find(|(name, restype, _)| format!("{name}.{restype}") == entry)
                    .unwrap_or_else(|| panic!("{module} has {entry}"))
                    .2
            }
            Inner::Bytes(_) => panic!("{module} is not a module's archive"),
        }
    }
}

/// Cuts `bytes` in half, so they no longer read.
pub fn cut(bytes: &mut Vec<u8>) {
    bytes.truncate(bytes.len() / 2);
}
