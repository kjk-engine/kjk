//! The short form of a record's name, and the permanent number of a part.

use crate::UniverseId;
use crate::wire::{ByteReader, DecodeError, Writer};

/// A name from a mod's or a project's records, such as
/// `kjk.vehicles:vehicle/speeder_bike`, as one number.
///
/// The number is worked out from the text alone. It is thus the same on every
/// computer, in every save and whatever other mods are there, and nobody has to
/// send or store a table of names. Two names with the same number are refused
/// when the records are loaded.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct InternId(pub u64);

impl InternId {
    /// There is no record.
    pub const NONE: Self = Self(0);

    /// The number of `name` (FNV-1a with 64 bits). Capital and small letters
    /// count as the same.
    pub const fn of(name: &str) -> Self {
        let bytes = name.as_bytes();
        let (mut hash, mut at) = (0xcbf2_9ce4_8422_2325_u64, 0);
        while at < bytes.len() {
            hash ^= bytes[at].to_ascii_lowercase() as u64;
            hash = hash.wrapping_mul(0x0100_0000_01b3);
            at += 1;
        }
        Self(hash)
    }

    pub const fn is_some(self) -> bool {
        self.0 != 0
    }

    pub fn encode(self, out: &mut Writer) {
        out.u64(self.0);
    }

    pub fn decode(input: &mut ByteReader<'_>) -> Result<Self, DecodeError> {
        Ok(Self(input.u64()?))
    }
}

/// The permanent number of one part, wherever it is fitted or stored. A mod
/// keeps its own data about the part under this number.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct PartInstanceId(pub u64);

impl From<UniverseId> for PartInstanceId {
    fn from(id: UniverseId) -> Self {
        Self(id.0)
    }
}
