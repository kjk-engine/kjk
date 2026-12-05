//! The byte form shared by snapshots, saves and recordings: little-endian,
//! fixed widths, no padding, floats by their bits. One state has exactly one
//! encoding, which is what makes a hash of it mean "the same state".

use std::fmt;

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
    pub fn u8(&mut self, value: u8) {
        self.0.push(value);
    }

    pub fn i8(&mut self, value: i8) {
        self.0.extend_from_slice(&value.to_le_bytes());
    }

    pub fn u16(&mut self, value: u16) {
        self.0.extend_from_slice(&value.to_le_bytes());
    }

    pub fn u32(&mut self, value: u32) {
        self.0.extend_from_slice(&value.to_le_bytes());
    }

    pub fn u64(&mut self, value: u64) {
        self.0.extend_from_slice(&value.to_le_bytes());
    }

    pub fn f32(&mut self, value: f32) {
        self.u32(value.to_bits());
    }

    pub fn bytes(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }

    /// A length (u32) and the bytes.
    pub fn section(&mut self, bytes: &[u8]) {
        self.u32(u32::try_from(bytes.len()).expect("sections stay under 4 GB"));
        self.bytes(bytes);
    }

    /// A string as a section of its UTF-8 bytes.
    pub fn string(&mut self, text: &str) {
        self.section(text.as_bytes());
    }
}
