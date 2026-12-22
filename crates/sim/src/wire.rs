//! The parts of the byte form that know the stored formats: their versions,
//! the pre-releases, and the reader that answers `since` by them. The byte
//! form itself (`DecodeError`, `Writer`, `ByteReader`) is `sim_core::wire`'s.

use std::ops::{Deref, DerefMut};

use sim_core::wire::ByteReader;
pub use sim_core::wire::DecodeError;
pub(crate) use sim_core::wire::Writer;

/// An optional value at a fixed width: a flag, then the value, or `blank`
/// in its place, so a record keeps one length whatever it holds (the
/// network's deltas XOR records of equal length).
pub(crate) fn write_fixed<T>(
    out: &mut Writer,
    value: Option<&T>,
    blank: &T,
    write: fn(&T, &mut Writer),
) {
    match value {
        Some(value) => {
            out.u8(1);
            write(value, out);
        }
        None => {
            out.u8(0);
            write(blank, out);
        }
    }
}

/// Reads what `write_fixed` wrote: an absent value must have left exactly
/// `blank`, so one state keeps one encoding.
pub(crate) fn read_fixed<T: PartialEq>(
    input: &mut Reader,
    blank: &T,
    read: fn(&mut Reader) -> Result<T, DecodeError>,
    what: &'static str,
) -> Result<Option<T>, DecodeError> {
    let at = input.at();
    let flag = input.u8()?;
    let value = read(input)?;
    match flag {
        0 if value == *blank => Ok(None),
        1 => Ok(Some(value)),
        _ => Err(input.invalid(what, at)),
    }
}

/// A format saves hold. A save's bytes carry all three, one inside
/// another (a snapshot's sheets, a companion's template, items' facts in
/// the scripts' state), so its readers know each one's version.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stored {
    Save,
    Snapshot,
    Pack,
}

/// The version of a stored format a change came in (`crate::since`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Since(pub Stored, pub u32);

/// A pre-release build whose snapshots carry a version that `main` later
/// gave to another change. A branch's build numbers its pending bumps
/// after the `main` it was cut from, so its saves' version means a
/// different layout on a later `main` (`crate::snapshot::PRERELEASES`).
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Prerelease {
    /// The release's tag, or the version and commit the build reports.
    pub name: &'static str,
    /// The snapshot version its saves carry.
    pub snapshot: u32,
    /// The snapshot version of the `main` it was built on. Its saves hold
    /// every change up to this one.
    pub base: u32,
    /// The save version its saves carry and the save version of the `main`
    /// it was built on, when its save version also means another layout
    /// on a later `main`. Its saves hold every save change up to the second.
    pub save: Option<(u32, u32)>,
    /// The later changes its saves also hold, of either format, in the
    /// layout `main` reads them by.
    pub holds: &'static [Since],
    /// The later changes its saves hold in an earlier layout than the one
    /// `main` reads them by.
    pub early: &'static [Early],
}

/// A change a pre-release wrote in an earlier layout than the one its
/// branch reached `main` with (`Prerelease::early`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Early {
    /// The Advanced enemy pacing as the build `v0.18.1 (6b2ea2a)` wrote
    /// it. A blade wielder's pace ends after the time it may next attack
    /// again, and has no wait between kicks. A duel ends after the charge
    /// flag, and has no time when the swing began.
    FirstPacing,
}

/// The versions of the stored formats bytes are in: their headers', or
/// this build's (`u32::MAX`: every `since` true) for bytes of this build.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Versions {
    pub save: u32,
    pub snapshot: u32,
    pub pack: u32,
    /// The pre-release the bytes are read as, if any. It changes what
    /// `since` answers only for a snapshot of its version.
    pub prerelease: Option<&'static Prerelease>,
}

impl Versions {
    pub const THIS_BUILD: Versions = Versions {
        save: u32::MAX,
        snapshot: u32::MAX,
        pack: u32::MAX,
        prerelease: None,
    };

    /// The numbers that this build writes into its files.
    pub const WRITTEN: Versions = Versions {
        save: crate::save::VERSION,
        snapshot: crate::snapshot::VERSION,
        pack: crate::pack::VERSION,
        prerelease: None,
    };

    pub fn encode(self, out: &mut Writer) {
        for version in [self.save, self.snapshot, self.pack] {
            out.u32(version);
        }
    }

    /// Reads what [`Self::encode`] wrote. This build has to be able to read each
    /// of the three formats.
    pub fn decode(input: &mut ByteReader) -> Result<Self, DecodeError> {
        let mut read = |what, limits| {
            let at = input.at();
            let version = input.u32()?;
            input.within(what, version, limits, at)
        };
        use crate::{pack, save, snapshot};
        Ok(Versions {
            save: read("the save format", save::OLDEST..=save::VERSION)?,
            snapshot: read("the snapshot format", snapshot::OLDEST..=snapshot::VERSION)?,
            pack: read("the pack format", pack::OLDEST..=pack::VERSION)?,
            prerelease: None,
        })
    }

    fn of(&mut self, format: Stored) -> &mut u32 {
        match format {
            Stored::Save => &mut self.save,
            Stored::Snapshot => &mut self.snapshot,
            Stored::Pack => &mut self.pack,
        }
    }
}

/// `a` or `pending` if later: a format's oldest version read, raised by a
/// pending `breaking` bump (`crate::pending::oldest`).
pub(crate) const fn later(a: u32, pending: u32) -> u32 {
    if pending > a { pending } else { a }
}

/// Reads fields in order, as `ByteReader` does, and knows the versions of
/// the stored formats the bytes are in. Every byte-reading method of
/// `ByteReader` is reached through `Deref`.
pub(crate) struct Reader<'a> {
    bytes: ByteReader<'a>,
    /// The stored formats' versions these bytes are in.
    versions: Versions,
}

impl<'a> Deref for Reader<'a> {
    type Target = ByteReader<'a>;

    fn deref(&self) -> &ByteReader<'a> {
        &self.bytes
    }
}

impl<'a> DerefMut for Reader<'a> {
    fn deref_mut(&mut self) -> &mut ByteReader<'a> {
        &mut self.bytes
    }
}

impl<'a> Reader<'a> {
    pub fn new(format: &'static str, bytes: &'a [u8]) -> Self {
        Reader {
            bytes: ByteReader::new(format, bytes),
            versions: Versions::THIS_BUILD,
        }
    }

    /// These bytes as written by `versions` of the stored formats: a part
    /// of a save read by a reader of its own (its scripts, a companion's
    /// template).
    pub fn with_versions(self, versions: Versions) -> Self {
        Reader { versions, ..self }
    }

    pub fn versions(&self) -> Versions {
        self.versions
    }

    /// Whether these bytes hold a change that came in `since`
    /// (`crate::since`): its format's version here is it or later.
    pub fn since(&self, since: Since) -> bool {
        if let Some(prerelease) = self.prerelease() {
            let base = match since.0 {
                Stored::Snapshot => Some(prerelease.base),
                Stored::Save => prerelease
                    .save
                    .filter(|&(version, _)| self.versions.save == version)
                    .map(|(_, base)| base),
                Stored::Pack => None,
            };
            if let Some(base) = base {
                return since.1 <= base || prerelease.holds.contains(&since);
            }
        }
        let mut versions = self.versions;
        *versions.of(since.0) >= since.1
    }

    /// Whether these bytes hold `early`, a change in the earlier layout a
    /// pre-release wrote it in. A decoder that reads the change when
    /// `since` its version also reads it in that layout when this is true.
    pub fn early(&self, early: Early) -> bool {
        self.prerelease()
            .is_some_and(|prerelease| prerelease.early.contains(&early))
    }

    /// The pre-release these bytes are read as, once their snapshot's
    /// version is the one its saves carry.
    fn prerelease(&self) -> Option<&'static Prerelease> {
        self.versions
            .prerelease
            .filter(|prerelease| self.versions.snapshot == prerelease.snapshot)
    }

    /// The 4-byte signature, then a u32 version of `format` from `oldest`
    /// to `current`: the one found, which `since` then answers by.
    pub fn header_since(
        &mut self,
        magic: &[u8; 4],
        format: Stored,
        oldest: u32,
        current: u32,
    ) -> Result<u32, DecodeError> {
        let found = self.check(magic, oldest, current)?;
        *self.versions.of(format) = found;
        Ok(found)
    }

    /// Fails unless every byte was read.
    pub fn finish(self) -> Result<(), DecodeError> {
        self.bytes.finish()
    }
}
