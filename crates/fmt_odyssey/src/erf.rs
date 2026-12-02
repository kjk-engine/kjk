//! ERF-family archives: `ERF `, `MOD `, `SAV ` and `HAK `, version `V1.0`.
//!
//! Header (160 bytes): signature, version, language count, localized string
//! size, entry count, localized string offset, key list offset, resource list
//! offset, build year, build day, description strref, 116 reserved bytes.
//! Key record (24 bytes): resref (16), resource id (u32), type (u16),
//! reserved (u16). Resource record (8 bytes): data offset, data size. The two
//! lists run in parallel: key `i` describes resource `i`.
//!
//! `write` makes an archive from resources: no localized strings, the key
//! list after the header, the resource list after it, then the data in the
//! keys' order. The build date is left at zero, so the same resources make
//! the same bytes.

use crate::reader::Reader;
use crate::{ArchiveEntry, FormatError, ResType, resref};

const FORMAT: &str = "ERF";
pub const HEADER_LEN: usize = 160;
const KEY_RECORD: usize = 24;
const RESOURCE_RECORD: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErfKind {
    Erf,
    Mod,
    Sav,
    Hak,
}

#[derive(Debug, Clone)]
pub struct Erf {
    pub kind: ErfKind,
    pub entries: Vec<ArchiveEntry>,
}

struct Header {
    kind: ErfKind,
    count: usize,
    keys: usize,
    resources: usize,
}

fn header(reader: &Reader) -> Result<Header, FormatError> {
    let tag = reader.slice(0, 8)?;
    let kind = match &tag[..4] {
        b"ERF " => ErfKind::Erf,
        b"MOD " => ErfKind::Mod,
        b"SAV " => ErfKind::Sav,
        b"HAK " => ErfKind::Hak,
        _ => {
            return Err(FormatError::Signature {
                format: FORMAT,
                found: tag.try_into().expect("slice of 8"),
            });
        }
    };
    if &tag[4..] != b"V1.0" {
        return Err(FormatError::Unsupported {
            format: FORMAT,
            what: format!("version {:?}", String::from_utf8_lossy(&tag[4..])),
        });
    }
    reader.slice(0, HEADER_LEN)?;
    Ok(Header {
        kind,
        count: reader.u32(16)? as usize,
        keys: reader.u32(24)? as usize,
        resources: reader.u32(28)? as usize,
    })
}

fn end_of(at: usize, count: usize, size: usize) -> Option<usize> {
    count.checked_mul(size)?.checked_add(at)
}

impl Erf {
    /// How many leading bytes `parse` needs: the header and both lists.
    pub fn table_end(header_bytes: &[u8]) -> Result<usize, FormatError> {
        let head = header(&Reader::new(FORMAT, header_bytes))?;
        end_of(head.keys, head.count, KEY_RECORD)
            .zip(end_of(head.resources, head.count, RESOURCE_RECORD))
            .map(|(keys, resources)| keys.max(resources).max(HEADER_LEN))
            .ok_or(FormatError::Truncated {
                format: FORMAT,
                needed: usize::MAX,
                len: header_bytes.len(),
            })
    }

    /// Parses the header and both lists; `bytes` may stop after them.
    pub fn parse(bytes: &[u8]) -> Result<Erf, FormatError> {
        let reader = Reader::new(FORMAT, bytes);
        let head = header(&reader)?;
        reader.table(head.keys, head.count, KEY_RECORD)?;
        reader.table(head.resources, head.count, RESOURCE_RECORD)?;
        let entries = (0..head.count)
            .map(|i| {
                let key = head.keys + i * KEY_RECORD;
                let resource = head.resources + i * RESOURCE_RECORD;
                Ok(ArchiveEntry {
                    resref: resref(reader.slice(key, 16)?),
                    restype: ResType(u32::from(reader.u16(key + 20)?)),
                    offset: reader.u32(resource)?,
                    size: reader.u32(resource + 4)?,
                    reserved: u32::from(reader.u16(key + 22)?),
                })
            })
            .collect::<Result<_, FormatError>>()?;
        Ok(Erf {
            kind: head.kind,
            entries,
        })
    }
}

/// An archive of `kind` holding `resources` (resref, type, bytes), in their
/// order (above). Refused when a resref is empty, contains NUL, is non-ASCII,
/// is longer than 16 bytes, `restype` exceeds `u16`, sizes/offsets exceed
/// `u32`, or two resources share a resref and a type.
pub fn write(kind: ErfKind, resources: &[(String, ResType, Vec<u8>)]) -> Result<Vec<u8>, String> {
    let mut seen = std::collections::BTreeSet::new();
    for (resref, restype, _) in resources {
        if resref.is_empty() || resref.len() > 16 || !resref.is_ascii() || resref.contains('\0') {
            return Err(format!(
                "{resref:?} is not a non-empty ASCII resref of 16 characters at most without NUL"
            ));
        }
        u16::try_from(restype.0).map_err(|_| {
            format!(
                "{resref}.{restype}: resource type {} does not fit in u16",
                restype.0
            )
        })?;
        if !seen.insert((resref.to_ascii_lowercase(), restype.0)) {
            return Err(format!("{resref}.{restype} is in the archive twice"));
        }
    }
    let count =
        u32::try_from(resources.len()).map_err(|_| "ERF entry count exceeds u32".to_string())?;
    let keys = HEADER_LEN;
    let key_bytes = resources
        .len()
        .checked_mul(KEY_RECORD)
        .ok_or_else(|| "ERF key table size overflow".to_string())?;
    let records = keys
        .checked_add(key_bytes)
        .ok_or_else(|| "ERF resource table offset overflow".to_string())?;
    let records_u32 =
        u32::try_from(records).map_err(|_| "ERF resource table offset exceeds u32".to_string())?;
    let resource_bytes = resources
        .len()
        .checked_mul(RESOURCE_RECORD)
        .ok_or_else(|| "ERF resource table size overflow".to_string())?;
    let mut at = records
        .checked_add(resource_bytes)
        .ok_or_else(|| "ERF data offset overflow".to_string())?;
    let total_payload = resources
        .iter()
        .try_fold(0usize, |acc, (_, _, bytes)| acc.checked_add(bytes.len()))
        .ok_or_else(|| "ERF total size overflow".to_string())?;
    let total_len = at
        .checked_add(total_payload)
        .ok_or_else(|| "ERF total size overflow".to_string())?;
    let mut out = Vec::with_capacity(total_len);
    let tag: &[u8; 4] = match kind {
        ErfKind::Erf => b"ERF ",
        ErfKind::Mod => b"MOD ",
        ErfKind::Sav => b"SAV ",
        ErfKind::Hak => b"HAK ",
    };
    out.extend_from_slice(tag);
    out.extend_from_slice(b"V1.0");
    for word in [
        0,
        0,
        count,
        HEADER_LEN as u32,
        keys as u32,
        records_u32,
        0,
        0,
        u32::MAX,
    ] {
        out.extend_from_slice(&word.to_le_bytes());
    }
    out.resize(HEADER_LEN, 0);
    for (id, (resref, restype, _)) in resources.iter().enumerate() {
        let mut name = [0u8; 16];
        name[..resref.len()].copy_from_slice(resref.to_ascii_lowercase().as_bytes());
        out.extend_from_slice(&name);
        let id_u32 = u32::try_from(id).map_err(|_| "ERF resource id exceeds u32".to_string())?;
        let restype_u16 = u16::try_from(restype.0)
            .map_err(|_| format!("ERF resource type {} exceeds u16", restype.0))?;
        out.extend_from_slice(&id_u32.to_le_bytes());
        out.extend_from_slice(&restype_u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
    }
    for (_, _, bytes) in resources {
        let offset =
            u32::try_from(at).map_err(|_| "ERF resource data offset exceeds u32".to_string())?;
        let size = u32::try_from(bytes.len())
            .map_err(|_| "ERF resource data size exceeds u32".to_string())?;
        out.extend_from_slice(&offset.to_le_bytes());
        out.extend_from_slice(&size.to_le_bytes());
        at = at
            .checked_add(bytes.len())
            .ok_or_else(|| "ERF data offset overflow".to_string())?;
    }
    for (_, _, bytes) in resources {
        out.extend_from_slice(bytes);
    }
    Ok(out)
}
