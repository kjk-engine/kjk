//! The byte form shared by snapshots, saves and recordings: little-endian,
//! fixed widths, no padding, floats by their bits. One state has exactly one
//! encoding, which is what makes a hash of it mean "the same state".

use std::fmt;
use std::ops::RangeInclusive;

use crate::limits::{OutOfLimits, within};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DecodeError {
    /// The first bytes are not this format's signature.
    Signature {
        format: &'static str,
        found: [u8; 4],
    },
    /// A version this build does not read.
    Version { format: &'static str, found: u32 },
    /// The data ends before a field it announces.
    Truncated {
        format: &'static str,
        needed: usize,
        len: usize,
    },
    /// A field holds a value no encoder writes.
    Invalid {
        format: &'static str,
        what: &'static str,
        at: usize,
    },
    /// A number is outside of its limits.
    Limit {
        format: &'static str,
        broken: OutOfLimits,
        at: usize,
    },
    /// Bytes are left after the last field.
    Trailing { format: &'static str, extra: usize },
}

impl fmt::Display for DecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DecodeError::Signature { format, found } => {
                write!(f, "{format}: not this format (starts with {found:?})")
            }
            DecodeError::Version { format, found } => {
                write!(f, "{format}: version {found} is not read by this build")
            }
            DecodeError::Truncated {
                format,
                needed,
                len,
            } => write!(f, "{format}: truncated, needs {needed} bytes, has {len}"),
            DecodeError::Invalid { format, what, at } => {
                write!(f, "{format}: invalid {what} at byte {at}")
            }
            DecodeError::Limit { format, broken, at } => {
                write!(f, "{format}: {broken} (at byte {at})")
            }
            DecodeError::Trailing { format, extra } => {
                write!(f, "{format}: {extra} bytes after the end")
            }
        }
    }
}

impl std::error::Error for DecodeError {}

#[derive(Default)]
pub struct Writer(pub Vec<u8>);

impl Writer {
    #[inline]
    pub fn u8(&mut self, value: u8) {
        self.0.push(value);
    }

    #[inline]
    pub fn i8(&mut self, value: i8) {
        self.0.extend_from_slice(&value.to_le_bytes());
    }

    #[inline]
    pub fn u16(&mut self, value: u16) {
        self.0.extend_from_slice(&value.to_le_bytes());
    }

    #[inline]
    pub fn u32(&mut self, value: u32) {
        self.0.extend_from_slice(&value.to_le_bytes());
    }

    #[inline]
    pub fn u64(&mut self, value: u64) {
        self.0.extend_from_slice(&value.to_le_bytes());
    }

    /// Minimal LEB128 encoding of `value` (1 byte for `0..=127`, at most 10).
    #[inline]
    pub fn varint(&mut self, mut value: u64) {
        loop {
            let byte = (value & 0x7f) as u8;
            value >>= 7;
            if value == 0 {
                self.0.push(byte);
                break;
            }
            self.0.push(byte | 0x80);
        }
    }

    /// Writes `value` as IEEE-754 bits, canonicalizing any NaN to the quiet
    /// positive NaN (`0x7fc0_0000`) so x86_64 and aarch64 hash NaN alike.
    #[inline]
    pub fn f32(&mut self, value: f32) {
        let bits = if value.is_nan() {
            0x7fc0_0000
        } else {
            value.to_bits()
        };
        self.u32(bits);
    }

    #[inline]
    pub fn bytes(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }

    /// A length (u32) and the bytes.
    #[inline]
    pub fn section(&mut self, bytes: &[u8]) {
        self.u32(u32::try_from(bytes.len()).expect("sections stay under 4 GB"));
        self.bytes(bytes);
    }

    /// A string as a section of its UTF-8 bytes.
    pub fn string(&mut self, text: &str) {
        self.section(text.as_bytes());
    }
}

/// Reads fields in order, failing as `Truncated` instead of panicking.
pub struct ByteReader<'a> {
    format: &'static str,
    bytes: &'a [u8],
    at: usize,
}

impl<'a> ByteReader<'a> {
    pub fn new(format: &'static str, bytes: &'a [u8]) -> Self {
        ByteReader {
            format,
            bytes,
            at: 0,
        }
    }

    /// The 4-byte signature, then a u32 version that must be `version`.
    pub fn header(&mut self, magic: &[u8; 4], version: u32) -> Result<(), DecodeError> {
        self.check(magic, version, version).map(|_| ())
    }

    /// The 4-byte signature, then a u32 version from `oldest` to `current`.
    /// The result is the version found.
    pub fn check(
        &mut self,
        magic: &[u8; 4],
        oldest: u32,
        current: u32,
    ) -> Result<u32, DecodeError> {
        let found: [u8; 4] = self.take(4)?.try_into().expect("take of 4");
        if &found != magic {
            return Err(DecodeError::Signature {
                format: self.format,
                found,
            });
        }
        let found = self.u32()?;
        if !(oldest..=current).contains(&found) {
            return Err(DecodeError::Version {
                format: self.format,
                found,
            });
        }
        Ok(found)
    }

    #[inline]
    pub fn take(&mut self, len: usize) -> Result<&'a [u8], DecodeError> {
        let end = self.at.checked_add(len).ok_or(DecodeError::Truncated {
            format: self.format,
            needed: usize::MAX,
            len: self.bytes.len(),
        })?;
        let slice = self.bytes.get(self.at..end).ok_or(DecodeError::Truncated {
            format: self.format,
            needed: end,
            len: self.bytes.len(),
        })?;
        self.at = end;
        Ok(slice)
    }

    #[inline]
    pub fn u8(&mut self) -> Result<u8, DecodeError> {
        Ok(self.take(1)?[0])
    }

    #[inline]
    pub fn i8(&mut self) -> Result<i8, DecodeError> {
        Ok(i8::from_le_bytes([self.u8()?]))
    }

    #[inline]
    pub fn u16(&mut self) -> Result<u16, DecodeError> {
        Ok(u16::from_le_bytes(self.array()?))
    }

    #[inline]
    pub fn u32(&mut self) -> Result<u32, DecodeError> {
        Ok(u32::from_le_bytes(self.array()?))
    }

    #[inline]
    pub fn u64(&mut self) -> Result<u64, DecodeError> {
        Ok(u64::from_le_bytes(self.array()?))
    }

    /// Minimal LEB128 decoding of a `u64` (rejects overflow and non-minimal
    /// encodings so one value keeps one byte sequence).
    #[inline]
    pub fn varint(&mut self) -> Result<u64, DecodeError> {
        let start = self.at;
        let mut value = 0u64;
        let mut shift = 0u32;
        loop {
            let byte = self.u8()?;
            if shift == 63 && byte > 1 {
                return Err(self.invalid("varint", start));
            }
            value |= u64::from(byte & 0x7f) << shift;
            if byte & 0x80 == 0 {
                if shift > 0 && byte == 0 {
                    return Err(self.invalid("varint", start));
                }
                return Ok(value);
            }
            shift += 7;
        }
    }

    #[inline]
    pub fn f32(&mut self) -> Result<f32, DecodeError> {
        Ok(f32::from_bits(self.u32()?))
    }

    #[inline]
    pub fn array<const N: usize>(&mut self) -> Result<[u8; N], DecodeError> {
        Ok(self.take(N)?.try_into().expect("take of N"))
    }

    /// A length (u32) and that many bytes.
    #[inline]
    pub fn section(&mut self) -> Result<&'a [u8], DecodeError> {
        let len = self.u32()? as usize;
        self.take(len)
    }

    /// Every byte that is left.
    pub fn rest(&mut self) -> &'a [u8] {
        let rest = &self.bytes[self.at..];
        self.at = self.bytes.len();
        rest
    }

    /// A string written by `Writer::string`.
    pub fn string(&mut self) -> Result<String, DecodeError> {
        let at = self.at;
        let bytes = self.section()?;
        String::from_utf8(bytes.to_vec()).map_err(|_| self.invalid("text (not UTF-8)", at))
    }

    /// Where the next field starts, for errors.
    #[inline]
    pub fn at(&self) -> usize {
        self.at
    }

    /// How many unread bytes remain in the input slice.
    pub fn remaining(&self) -> usize {
        self.bytes.len().saturating_sub(self.at)
    }

    pub fn invalid(&self, what: &'static str, at: usize) -> DecodeError {
        DecodeError::Invalid {
            format: self.format,
            what,
            at,
        }
    }

    /// The error for a number that starts at byte `at` and breaks its limits.
    pub fn beyond(&self, broken: OutOfLimits, at: usize) -> DecodeError {
        DecodeError::Limit {
            format: self.format,
            broken,
            at,
        }
    }

    /// Returns `value`, which starts at byte `at`, when it is within `limits`.
    pub fn within<T: PartialOrd + fmt::Display>(
        &self,
        what: &'static str,
        value: T,
        limits: RangeInclusive<T>,
        at: usize,
    ) -> Result<T, DecodeError> {
        within(what, value, limits).map_err(|broken| self.beyond(broken, at))
    }

    /// Fails unless every byte was read.
    pub fn finish(self) -> Result<(), DecodeError> {
        match self.bytes.len() - self.at {
            0 => Ok(()),
            extra => Err(DecodeError::Trailing {
                format: self.format,
                extra,
            }),
        }
    }
}
