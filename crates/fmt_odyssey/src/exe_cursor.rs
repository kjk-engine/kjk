//! The mouse cursors in a game's Windows executable (`swkotor.exe`,
//! `swkotor2.exe`). Both games draw their cursors from the executable's
//! resources, and not from their texture files. A cursor group
//! (`RT_GROUP_CURSOR`) lists the pictures of one cursor at its sizes. Each
//! picture (`RT_CURSOR`) is the pointing pixel, the hotspot, followed by a
//! Windows bitmap of the colours and a mask of the clear pixels.
//!
//! In both games, group 1 is the arrow, and group 2 is the arrow while a
//! mouse button is held, whose ring glows.

use crate::FormatError;
use crate::reader::Reader;

const FORMAT: &str = "executable cursor";

/// The resource type of one cursor picture.
const RT_CURSOR: u32 = 1;
/// The resource type of a cursor group.
const RT_GROUP_CURSOR: u32 = 12;
/// The resource table's place among the optional header's data
/// directories.
const RESOURCE_TABLE: usize = 2;
/// The high bit of a resource directory entry: a name given as a string,
/// or an entry that leads to a further directory.
const HIGH: u32 = 0x8000_0000;

/// The games' arrow.
pub const ARROW: u32 = 1;
/// The games' arrow while a mouse button is held.
pub const ARROW_PRESSED: u32 = 2;

/// One cursor picture. `hotspot` is the pixel that points, from the
/// picture's top left. `rgba` holds the pixels as RGBA8, rows from the top.
#[derive(Debug, Clone, PartialEq)]
pub struct Cursor {
    pub width: u32,
    pub height: u32,
    pub hotspot: (u16, u16),
    pub rgba: Vec<u8>,
}

fn unsupported(what: impl Into<String>) -> FormatError {
    FormatError::Unsupported {
        format: FORMAT,
        what: what.into(),
    }
}

fn add(base: usize, offset: usize) -> Result<usize, FormatError> {
    base.checked_add(offset)
        .ok_or_else(|| unsupported("offset overflow"))
}

fn mul(a: usize, b: usize) -> Result<usize, FormatError> {
    a.checked_mul(b).ok_or_else(|| unsupported("size overflow"))
}

/// A section of the executable: where it is in memory and in the file.
struct Section {
    address: u32,
    size: u32,
    raw: u32,
    raw_size: u32,
}

/// The executable's sections and its resource table.
struct Image<'a> {
    reader: Reader<'a>,
    sections: Vec<Section>,
    /// The file offset of the resource table's root directory.
    resources: usize,
}

impl<'a> Image<'a> {
    fn read(exe: &'a [u8]) -> Result<Image<'a>, FormatError> {
        let reader = Reader::new(FORMAT, exe);
        if reader.slice(0, 2)? != b"MZ" {
            return Err(signature(exe));
        }
        let pe = reader.u32(0x3c)? as usize;
        if reader.slice(pe, 4)? != b"PE\0\0" {
            return Err(signature(exe));
        }
        let count = reader.u16(add(pe, 6)?)? as usize;
        let optional = add(pe, 24)?;
        let optional_size = reader.u16(add(pe, 20)?)? as usize;
        let (counted_off, dir_off) = match reader.u16(optional)? {
            0x10b => (92usize, 96usize),
            0x20b => (108usize, 112usize),
            magic => return Err(unsupported(format!("optional header {magic:#x}"))),
        };
        let table_end = dir_off + 8 * (RESOURCE_TABLE + 1);
        if optional_size < table_end {
            return Err(unsupported("no resource table"));
        }
        let counted = add(optional, counted_off)?;
        let directories = add(optional, dir_off)?;
        if (reader.u32(counted)? as usize) <= RESOURCE_TABLE {
            return Err(unsupported("no resource table"));
        }
        let table = reader.u32(add(directories, 8 * RESOURCE_TABLE)?)?;
        let sections_start = add(optional, optional_size)?;
        let mut sections = Vec::with_capacity(count);
        for nth in 0..count {
            let at = add(sections_start, mul(40, nth)?)?;
            sections.push(Section {
                size: reader.u32(add(at, 8)?)?,
                address: reader.u32(add(at, 12)?)?,
                raw_size: reader.u32(add(at, 16)?)?,
                raw: reader.u32(add(at, 20)?)?,
            });
        }
        let mut image = Image {
            reader,
            sections,
            resources: 0,
        };
        if table == 0 {
            return Err(unsupported("no resource table"));
        }
        image.resources = image.offset(table)?;
        Ok(image)
    }

    /// The file offset of the memory address `address` (relative to the
    /// image's base).
    fn offset(&self, address: u32) -> Result<usize, FormatError> {
        self.sections
            .iter()
            .find(|section| {
                address >= section.address
                    && address - section.address < section.size.max(section.raw_size)
            })
            .filter(|section| address - section.address < section.raw_size)
            .and_then(|section| {
                let rel = address - section.address;
                let file_off = u64::from(rel).checked_add(u64::from(section.raw))?;
                usize::try_from(file_off).ok()
            })
            .ok_or_else(|| unsupported(format!("address {address:#x} outside the file")))
    }

    /// The entry of the resource directory at `directory` (from the
    /// table's start) whose number is `id`, or its first entry.
    fn entry(&self, directory: u32, id: Option<u32>) -> Result<Option<u32>, FormatError> {
        let at = add(self.resources, directory as usize)?;
        let named = self.reader.u16(add(at, 12)?)? as usize;
        let numbered = self.reader.u16(add(at, 14)?)? as usize;
        let entries = add(at, 16)?;
        for nth in 0..add(named, numbered)? {
            let entry = add(entries, mul(8, nth)?)?;
            let name = self.reader.u32(entry)?;
            if id.is_none_or(|id| name & HIGH == 0 && name == id) {
                return Ok(Some(self.reader.u32(add(entry, 4)?)?));
            }
        }
        Ok(None)
    }

    /// The bytes of the resource of `kind` numbered `id`, in its first
    /// language. None when the executable has no such resource.
    fn resource(&self, kind: u32, id: u32) -> Result<Option<&'a [u8]>, FormatError> {
        let Some(of_kind) = self.entry(0, Some(kind))? else {
            return Ok(None);
        };
        if of_kind & HIGH == 0 {
            return Err(unsupported("a resource type without a directory"));
        }
        let Some(mut leaf) = self.entry(of_kind & !HIGH, Some(id))? else {
            return Ok(None);
        };
        // Down through the languages to the data.
        for _ in 0..4 {
            if leaf & HIGH == 0 {
                break;
            }
            leaf = self
                .entry(leaf & !HIGH, None)?
                .ok_or_else(|| unsupported("an empty resource directory"))?;
        }
        if leaf & HIGH != 0 {
            return Err(unsupported("resource directories too deep"));
        }
        let data = add(self.resources, leaf as usize)?;
        let address = self.reader.u32(data)?;
        let size = self.reader.u32(add(data, 4)?)? as usize;
        Ok(Some(self.reader.slice(self.offset(address)?, size)?))
    }

    /// The largest picture of cursor group `group`, or none when absent.
    fn cursor(&self, group: u32) -> Result<Option<Cursor>, FormatError> {
        let Some(listed) = self.resource(RT_GROUP_CURSOR, group)? else {
            return Ok(None);
        };
        let list = Reader::new(FORMAT, listed);
        let count = list.u16(4)? as usize;
        let mut best: Option<(u32, u16, u16)> = None;
        for nth in 0..count {
            let at = add(6, mul(14, nth)?)?;
            let (width, bits, id) = (list.u16(at)?, list.u16(at + 6)?, list.u16(at + 12)?);
            let better = best.is_none_or(|(most, deepest, _)| {
                u32::from(width) > most || (u32::from(width) == most && bits > deepest)
            });
            if better {
                best = Some((u32::from(width), bits, id));
            }
        }
        let Some((_, _, id)) = best else {
            return Ok(None);
        };
        let Some(picture) = self.resource(RT_CURSOR, u32::from(id))? else {
            return Err(unsupported(format!("cursor picture {id} missing")));
        };
        picture_of(picture).map(Some)
    }
}

fn signature(exe: &[u8]) -> FormatError {
    let mut found = [0u8; 8];
    for (to, from) in found.iter_mut().zip(exe) {
        *to = *from;
    }
    FormatError::Signature {
        format: FORMAT,
        found,
    }
}

/// The largest picture of the cursor group `group` in the executable
/// `exe`. None when the executable has no such group.
pub fn cursor(exe: &[u8], group: u32) -> Result<Option<Cursor>, FormatError> {
    Image::read(exe)?.cursor(group)
}

/// The largest picture of each cursor group in `groups`, parsing the
/// executable once.
pub fn cursors(exe: &[u8], groups: &[u32]) -> Result<Vec<Option<Cursor>>, FormatError> {
    let image = Image::read(exe)?;
    groups.iter().map(|&group| image.cursor(group)).collect()
}

/// One cursor picture: its hotspot, then a Windows bitmap twice as tall as
/// the cursor, its colours over its mask.
fn picture_of(bytes: &[u8]) -> Result<Cursor, FormatError> {
    let reader = Reader::new(FORMAT, bytes);
    let hotspot = (reader.u16(0)?, reader.u16(2)?);
    let header = 4;
    if reader.slice(header, 8)? == b"\x89PNG\r\n\x1a\n" {
        return Err(unsupported("a cursor picture in PNG"));
    }
    let header_size = reader.u32(header)? as usize;
    if header_size < 40 {
        return Err(unsupported(format!("bitmap header size {header_size}")));
    }
    let width = reader.u32(header + 4)? as i32;
    let tall = reader.u32(header + 8)? as i32;
    let bits = reader.u16(header + 14)?;
    let compression = reader.u32(header + 16)?;
    let colours_used = reader.u32(header + 32)? as usize;
    if compression != 0 {
        return Err(unsupported(format!("compression {compression}")));
    }
    if !matches!(bits, 1 | 4 | 8 | 24 | 32) {
        return Err(unsupported(format!("{bits} bits a pixel")));
    }
    let abs_tall = tall.unsigned_abs();
    if !(1..=256).contains(&width) || !(2..=512).contains(&abs_tall) || !abs_tall.is_multiple_of(2)
    {
        return Err(unsupported(format!("a picture {width} by {tall}")));
    }
    let (width, height) = (width as usize, (abs_tall / 2) as usize);
    let hotspot = (
        hotspot.0.min((width - 1) as u16),
        hotspot.1.min((height - 1) as u16),
    );
    let bottom_up = tall > 0;
    let palette_size = if bits <= 8 {
        if colours_used > 0 {
            colours_used.min(1 << bits)
        } else {
            1 << bits
        }
    } else {
        0
    };
    let palette_start = add(header, header_size)?;
    let palette_bytes = mul(4, palette_size)?;
    let palette = reader.slice(palette_start, palette_bytes)?;
    let colours = add(palette_start, palette_bytes)?;
    let stride = (width * bits as usize).div_ceil(32) * 4;
    let colour_bytes = mul(stride, height)?;
    let mask = add(colours, colour_bytes)?;
    let mask_stride = width.div_ceil(32) * 4;
    // Read the rows the bitmap holds, then turn them right way up.
    let colour_rows = reader.slice(colours, colour_bytes)?;
    let mask_rows = reader.slice(mask, mul(mask_stride, height)?)?;
    let has_alpha = bits == 32
        && (0..width * height).any(|pixel| {
            let (row, x) = (pixel / width, pixel % width);
            colour_rows[row * stride + 4 * x + 3] != 0
        });
    let mut rgba = vec![0u8; width * height * 4];
    for y in 0..height {
        let row = if bottom_up { height - 1 - y } else { y };
        let line = &colour_rows[row * stride..(row + 1) * stride];
        let masks = &mask_rows[row * mask_stride..(row + 1) * mask_stride];
        for x in 0..width {
            let [r, g, b, alpha] = match bits {
                32 => [
                    line[4 * x + 2],
                    line[4 * x + 1],
                    line[4 * x],
                    line[4 * x + 3],
                ],
                24 => [line[3 * x + 2], line[3 * x + 1], line[3 * x], 255],
                _ => {
                    let bit = x * bits as usize;
                    let shift = 8 - bits as usize - bit % 8;
                    let index = ((line[bit / 8] >> shift) & ((1u16 << bits) - 1) as u8) as usize;
                    let colour = palette.get(4 * index..4 * index + 4).ok_or_else(|| {
                        unsupported(format!("colour {index} outside the palette"))
                    })?;
                    [colour[2], colour[1], colour[0], 255]
                }
            };
            let clear = (masks[x / 8] >> (7 - x % 8)) & 1 == 1;
            let alpha = if has_alpha {
                alpha
            } else if clear {
                0
            } else {
                255
            };
            let at = (y * width + x) * 4;
            rgba[at..at + 4].copy_from_slice(&[r, g, b, alpha]);
        }
    }
    Ok(Cursor {
        width: width as u32,
        height: height as u32,
        hotspot,
        rgba,
    })
}
