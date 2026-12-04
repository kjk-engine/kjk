//! RIM archives, version `V1.0`.
//!
//! Header: signature `RIM V1.0`, 4 reserved bytes, entry count, entry table
//! offset. Entry (32 bytes): resref (16), type (u16), 2 reserved bytes,
//! resource id (u32), data offset, data size. The type is read as 16 bits, as
//! both references do; the 2 bytes after it are kept in `reserved` so that
//! a non-zero value shows up in reports.

use crate::reader::Reader;
use crate::{ArchiveEntry, FormatError, ResType, resref};

const FORMAT: &str = "RIM";
pub const HEADER_LEN: usize = 20;
const WRITE_HEADER_LEN: usize = 120;
const RECORD: usize = 32;

#[derive(Debug, Clone)]
pub struct Rim {
    pub entries: Vec<ArchiveEntry>,
}

impl Rim {
    /// How many leading bytes `parse` needs: the header and the entry table.
    pub fn table_end(header: &[u8]) -> Result<usize, FormatError> {
        let reader = Reader::new(FORMAT, header);
        reader.expect_tag(b"RIM V1.0")?;
        let count = reader.u32(12)? as usize;
        let table = reader.u32(16)? as usize;
        count
            .checked_mul(RECORD)
            .and_then(|len| len.checked_add(table))
            .map(|end| end.max(HEADER_LEN))
            .ok_or(FormatError::Truncated {
                format: FORMAT,
                needed: usize::MAX,
                len: header.len(),
            })
    }

    /// Parses the header and entry table; `bytes` may stop after the table.
    pub fn parse(bytes: &[u8]) -> Result<Rim, FormatError> {
        let reader = Reader::new(FORMAT, bytes);
        reader.expect_tag(b"RIM V1.0")?;
        let count = reader.u32(12)? as usize;
        let table = reader.u32(16)? as usize;
        reader.table(table, count, RECORD)?;
        let entries = (0..count)
            .map(|i| table + i * RECORD)
            .map(|record| {
                Ok(ArchiveEntry {
                    resref: resref(reader.slice(record, 16)?),
                    restype: ResType(u32::from(reader.u16(record + 16)?)),
                    reserved: u32::from(reader.u16(record + 18)?),
                    offset: reader.u32(record + 24)?,
                    size: reader.u32(record + 28)?,
                })
            })
            .collect::<Result<_, FormatError>>()?;
        Ok(Rim { entries })
    }
}

/// Serializes `resources` `(resref, restype, bytes)` into a `RIM V1.0` archive.
/// Refused if any resref is empty, exceeds 16 ASCII bytes, or contains NUL,
/// two entries share `(resref, restype)`, `restype` exceeds `u16`, or
/// sizes/offsets exceed `u32`.
pub fn write(resources: &[(String, ResType, Vec<u8>)]) -> Result<Vec<u8>, String> {
    crate::validate_archive_resources(resources)?;

    let count = resources.len();
    let count_u32 =
        u32::try_from(count).map_err(|_| format!("RIM entry count {count} exceeds u32 range"))?;
    let table_offset = WRITE_HEADER_LEN;
    let table_offset_u32 =
        u32::try_from(table_offset).map_err(|_| "RIM table offset exceeds u32 range")?;
    let mut data_offset = count
        .checked_mul(RECORD)
        .and_then(|n| table_offset.checked_add(n))
        .ok_or_else(|| "RIM data offset overflows usize".to_string())?;
    let payload_len = resources
        .iter()
        .try_fold(0usize, |acc, (_, _, bytes)| acc.checked_add(bytes.len()))
        .ok_or_else(|| "RIM payload size overflows usize".to_string())?;
    let total_len = data_offset
        .checked_add(payload_len)
        .ok_or_else(|| "RIM total size overflows usize".to_string())?;
    let mut out = Vec::with_capacity(total_len);

    out.extend_from_slice(b"RIM V1.0");
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&count_u32.to_le_bytes());
    out.extend_from_slice(&table_offset_u32.to_le_bytes());
    out.resize(WRITE_HEADER_LEN, 0);

    for (id, (name, restype, bytes)) in resources.iter().enumerate() {
        let mut resref_buf = [0u8; 16];
        resref_buf[..name.len()].copy_from_slice(name.to_ascii_lowercase().as_bytes());
        let restype_u16 = u16::try_from(restype.0)
            .map_err(|_| format!("restype {restype} ({}) exceeds u16 range", restype.0))?;
        let id_u32 = u32::try_from(id).map_err(|_| format!("RIM entry id {id} exceeds u32"))?;
        let offset_u32 = u32::try_from(data_offset)
            .map_err(|_| format!("RIM data offset {data_offset} exceeds u32 range"))?;
        let size_u32 = u32::try_from(bytes.len())
            .map_err(|_| format!("RIM resource size {} exceeds u32 range", bytes.len()))?;
        out.extend_from_slice(&resref_buf);
        out.extend_from_slice(&restype_u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&id_u32.to_le_bytes());
        out.extend_from_slice(&offset_u32.to_le_bytes());
        out.extend_from_slice(&size_u32.to_le_bytes());
        data_offset = data_offset
            .checked_add(bytes.len())
            .ok_or_else(|| "RIM data offset overflows usize".to_string())?;
    }

    for (_, _, bytes) in resources {
        out.extend_from_slice(bytes);
    }
    Ok(out)
}
