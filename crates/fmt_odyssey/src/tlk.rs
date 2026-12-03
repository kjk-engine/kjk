//! TLK V3.0: the talk table (`dialog.tlk`), every string the game shows or
//! speaks, indexed by strref.
//!
//! Header (20 bytes): `TLK V3.0`, language id, entry count, offset of the
//! string data. Entry (40 bytes): flags, sound resref (16), volume variance,
//! pitch variance, string offset (from the string data), string size, sound
//! length (float). A string is present only when flag bit 0 is set; both
//! references read it only then.

use std::collections::BTreeMap;

use crate::reader::Reader;
use crate::{FormatError, resref};

const FORMAT: &str = "TLK";
const HEADER_LEN: usize = 20;
const ENTRY_LEN: usize = 40;

pub const TEXT_PRESENT: u32 = 1;
pub const SOUND_PRESENT: u32 = 2;
pub const SOUND_LENGTH_PRESENT: u32 = 4;

/// The bit a strref has set when it names a line another game's talk table
/// lends (`Tlk::lent`). No line of either game's own table has it.
pub const LENT_FLAG: u32 = 0x0100_0000;

#[derive(Debug, Clone, PartialEq)]
pub struct Tlk {
    pub language: u32,
    pub entries: Vec<TlkEntry>,
    /// The lines another game's talk table lends this one, each by its
    /// strref there with `LENT_FLAG` set. KOTOR 1's table holds the names
    /// and descriptions of the KOTOR 2 Force powers a KOTOR 1 character may
    /// learn this way.
    pub lent: BTreeMap<u32, TlkEntry>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TlkEntry {
    pub flags: u32,
    pub sound: String,
    pub volume_variance: u32,
    pub pitch_variance: u32,
    /// Bytes in the game's code page; empty when `TEXT_PRESENT` is clear.
    pub text: Vec<u8>,
    /// The sound length, as bits.
    pub sound_length: u32,
}

impl Tlk {
    pub fn parse(bytes: &[u8]) -> Result<Tlk, FormatError> {
        let reader = Reader::new(FORMAT, bytes);
        reader.expect_tag(b"TLK V3.0")?;
        reader.slice(0, HEADER_LEN)?;
        let language = reader.u32(8)?;
        let count = reader.u32(12)? as usize;
        let strings = reader.u32(16)? as usize;
        reader.table(HEADER_LEN, count, ENTRY_LEN)?;
        let entries = (0..count)
            .map(|i| {
                let at = HEADER_LEN + i * ENTRY_LEN;
                let flags = reader.u32(at)?;
                let offset = reader.u32(at + 28)? as usize;
                let size = reader.u32(at + 32)? as usize;
                let text = if flags & TEXT_PRESENT != 0 {
                    reader.slice(strings + offset, size)?.to_vec()
                } else {
                    Vec::new()
                };
                Ok(TlkEntry {
                    flags,
                    sound: resref(reader.slice(at + 4, 16)?),
                    volume_variance: reader.u32(at + 20)?,
                    pitch_variance: reader.u32(at + 24)?,
                    text,
                    sound_length: reader.u32(at + 36)?,
                })
            })
            .collect::<Result<_, FormatError>>()?;
        Ok(Tlk {
            language,
            entries,
            lent: BTreeMap::new(),
        })
    }

    /// The text for a strref, or `None` when out of range or absent. A
    /// strref with `LENT_FLAG` set reads a lent line.
    pub fn text(&self, strref: u32) -> Option<&[u8]> {
        let entry = match strref & LENT_FLAG {
            0 => self.entries.get(strref as usize)?,
            _ => self.lent.get(&strref)?,
        };
        (entry.flags & TEXT_PRESENT != 0).then_some(entry.text.as_slice())
    }

    /// Appends `entry` to the end of `self.entries` and returns its assigned
    /// 0-based `u32` strref.
    pub fn append(&mut self, entry: TlkEntry) -> u32 {
        let strref = self.entries.len() as u32;
        self.entries.push(entry);
        strref
    }

    /// Serializes this talk table in binary `TLK V3.0` format (`self.lent`
    /// is runtime-only and not written). Refused if any entry's `sound`
    /// exceeds 16 ASCII bytes, is non-ASCII, or contains NUL, or if entry
    /// count / string offsets / sizes exceed `u32`.
    pub fn write(&self) -> Result<Vec<u8>, String> {
        for (idx, entry) in self.entries.iter().enumerate() {
            if entry.sound.len() > 16
                || !entry.sound.is_ascii()
                || entry.sound.bytes().any(|b| b == 0)
            {
                return Err(format!(
                    "TLK entry {idx} sound {:?} must be ASCII of at most 16 bytes without NUL",
                    entry.sound
                ));
            }
        }

        let count = self.entries.len();
        let count_u32 = u32::try_from(count)
            .map_err(|_| format!("TLK entry count {count} exceeds u32 range"))?;
        let strings_offset = count
            .checked_mul(ENTRY_LEN)
            .and_then(|n| HEADER_LEN.checked_add(n))
            .ok_or_else(|| "TLK string table offset overflows usize".to_string())?;
        let strings_offset_u32 = u32::try_from(strings_offset)
            .map_err(|_| "TLK string table offset exceeds u32 range".to_string())?;
        let string_bytes = self
            .entries
            .iter()
            .filter(|e| e.flags & TEXT_PRESENT != 0)
            .try_fold(0usize, |acc, e| acc.checked_add(e.text.len()))
            .ok_or_else(|| "TLK string data size overflows usize".to_string())?;
        let total_len = strings_offset
            .checked_add(string_bytes)
            .ok_or_else(|| "TLK total size overflows usize".to_string())?;

        let mut out = Vec::with_capacity(total_len);
        out.extend_from_slice(b"TLK V3.0");
        out.extend_from_slice(&self.language.to_le_bytes());
        out.extend_from_slice(&count_u32.to_le_bytes());
        out.extend_from_slice(&strings_offset_u32.to_le_bytes());

        let mut offset = 0u32;
        for (idx, entry) in self.entries.iter().enumerate() {
            out.extend_from_slice(&entry.flags.to_le_bytes());
            let mut sound = [0u8; 16];
            let lower = entry.sound.to_ascii_lowercase();
            let raw = lower.as_bytes();
            sound[..raw.len()].copy_from_slice(raw);
            out.extend_from_slice(&sound);
            out.extend_from_slice(&entry.volume_variance.to_le_bytes());
            out.extend_from_slice(&entry.pitch_variance.to_le_bytes());
            if entry.flags & TEXT_PRESENT != 0 {
                let size = u32::try_from(entry.text.len()).map_err(|_| {
                    format!(
                        "TLK entry {idx} text length {} exceeds u32 range",
                        entry.text.len()
                    )
                })?;
                out.extend_from_slice(&offset.to_le_bytes());
                out.extend_from_slice(&size.to_le_bytes());
                offset = offset
                    .checked_add(size)
                    .ok_or_else(|| "TLK string data offset exceeds u32 range".to_string())?;
            } else {
                out.extend_from_slice(&0u32.to_le_bytes());
                out.extend_from_slice(&0u32.to_le_bytes());
            }
            out.extend_from_slice(&entry.sound_length.to_le_bytes());
        }

        for entry in &self.entries {
            if entry.flags & TEXT_PRESENT != 0 {
                out.extend_from_slice(&entry.text);
            }
        }
        Ok(out)
    }
}

/// A talk-table string as the games show it: what it holds in braces out
/// (developer notes, and TSL's sort keys before item names: "{cr 02}Crystal,
/// Rubat"), nested braces too; a stray closing brace stays.
pub fn unbraced(raw: &[u8]) -> Vec<u8> {
    let mut depth = 0usize;
    let mut out = Vec::with_capacity(raw.len());
    for &byte in raw {
        match byte {
            b'{' => depth += 1,
            b'}' if depth > 0 => depth -= 1,
            _ if depth > 0 => {}
            _ => out.push(byte),
        }
    }
    out
}
