//! Seam 5 incremental per-cell stash (`PR 4.1c` / `H2` / `S8` / `M13`).
//!
//! Replaces O(N)-module full-stash re-encoding (`Stash::new`) with an
//! incremental `BTreeMap<CellId, StashedCellEntry>` where each cell owns its
//! own LZ4-compressed bytes + per-cell BLAKE3 digest. Demoting a cell encodes,
//! compresses, and hashes ONLY that single cell (`< 1 ms p99` even with 45+
//! stashed cells), and the universe stash digest is a fast BLAKE3 fold of
//! `(cell_id, entry.digest)` in ascending `CellId` order.
//!
//! Each `StashedCellEntry` unifies both entity snapshot state AND
//! `CellScriptState` (`M13`) plus the cell's random streams and counters
//! ([`CellSources`], `M8` / `S14`).

use std::collections::BTreeMap;
use std::sync::Arc;

use sim_core::universe::{
    CellFrame, CellKind, FrameForces, FrameMotion, GravityField, Medium, Tier, TimeRule,
};
use sim_core::{CellId, DecodeError, DetQuat, OutOfLimits, SimId, within};

use crate::cell_world::{CellSources, CellState};
use crate::wire::{Reader, Versions, Writer};

/// How many bytes a stored cell takes at most when it is unpacked. A large
/// module takes about 1 MiB. A damaged file cannot ask for more memory.
pub const MAX_CELL_BYTES: usize = 64 << 20;

/// Checks the unpacked size of a stored cell.
fn check_size(bytes: usize) -> Result<(), OutOfLimits> {
    let what = "the unpacked size of a stored cell in bytes";
    within(what, bytes, 0..=MAX_CELL_BYTES).map(drop)
}

/// One demoted cell's unified, LZ4-compressed, integrity-hashed stash record (`H2` / `M13` / `S14`).
#[derive(Clone, Debug)]
pub struct StashedCellEntry {
    pub cell_id: CellId,
    pub frame: CellFrame,
    pub module_name: String,
    /// The numbers it never gave out stay with it, so it can come back when the
    /// campaign has none left to lease.
    pub sources: CellSources,
    /// LZ4-compressed `(Versions || CellState)` bytes (size-prepended).
    pub compressed_bytes: Arc<[u8]>,
    /// BLAKE3 digest of the uncompressed payload (computed once on demotion!).
    pub digest: [u8; 32],
    /// One past the highest `SimId` inside this stashed cell.
    pub ids_end: u32,
}

impl StashedCellEntry {
    /// Encodes, hashes, and LZ4-compresses ONLY this single cell (`O(1)` in total stashed cell count!).
    /// It fails when the cell is so large that [`Self::decompress`] would refuse it.
    pub fn compress(
        cell_id: CellId,
        frame: CellFrame,
        module_name: String,
        state: &CellState,
        sources: CellSources,
    ) -> Result<Self, OutOfLimits> {
        let mut payload = Writer::default();
        // A later build reads the cell with these.
        Versions::WRITTEN.encode(&mut payload);
        for bytes in state.encode() {
            payload.section(&bytes);
        }
        check_size(payload.0.len())?;

        let digest = *blake3::hash(&payload.0).as_bytes();
        let compressed = lz4_flex::compress_prepend_size(&payload.0);
        let ids_end = (state.snapshot)
            .entities
            .iter()
            .map(|e| e.id.0.saturating_add(1))
            .max()
            .unwrap_or(0);

        Ok(Self {
            cell_id,
            frame,
            module_name,
            sources,
            compressed_bytes: Arc::from(compressed.into_boxed_slice()),
            digest,
            ids_end,
        })
    }

    /// Decompresses, verifies BLAKE3 integrity, and restores the [`CellState`].
    pub fn decompress(&self) -> Result<CellState, DecodeError> {
        let mut packed = Reader::new("StashedCellEntry", &self.compressed_bytes);
        let size = packed.u32()? as usize;
        check_size(size).map_err(|broken| packed.beyond(broken, 0))?;
        let raw = lz4_flex::decompress(packed.rest(), size)
            .map_err(|_| packed.invalid("lz4 payload", 0))?;
        let actual = *blake3::hash(&raw).as_bytes();
        if actual != self.digest {
            return Err(DecodeError::Invalid {
                format: "StashedCellEntry",
                what: "blake3 digest mismatch",
                at: 0,
            });
        }
        let mut r = Reader::new("StashedCellEntry", &raw);
        let versions = Versions::decode(&mut r)?;
        let state = [r.section()?, r.section()?];
        r.finish()?;
        CellState::decode(state, versions)
    }

    pub(crate) fn encode_wire(&self, out: &mut Writer) {
        out.u32(self.cell_id.0);
        encode_cell_frame(&self.frame, out);
        out.string(&self.module_name);
        self.sources.encode(out);
        out.bytes(&self.digest);
        out.u32(self.ids_end);
        out.section(&self.compressed_bytes);
    }

    pub(crate) fn decode_wire(input: &mut Reader<'_>) -> Result<Self, DecodeError> {
        let cell_id = CellId(input.u32()?);
        let frame = decode_cell_frame(input)?;
        let module_name = input.string()?;
        let sources = CellSources::decode(input)?;
        let digest: [u8; 32] = input.take(32)?.try_into().expect("32 bytes");
        let ids_end = input.u32()?;
        let len = input.u32()? as usize;
        let compressed_bytes: Arc<[u8]> = Arc::from(input.take(len)?.to_vec().into_boxed_slice());
        Ok(Self {
            cell_id,
            frame,
            module_name,
            sources,
            compressed_bytes,
            digest,
            ids_end,
        })
    }
}

/// Incremental O(1)-per-cell stash store (`H2` / `S8`).
#[derive(Clone, Debug, Default)]
pub struct IncrementalStash {
    entries: BTreeMap<CellId, StashedCellEntry>,
}

impl IncrementalStash {
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn contains_key(&self, cell_id: &CellId) -> bool {
        self.entries.contains_key(cell_id)
    }

    pub fn get(&self, cell_id: &CellId) -> Option<&StashedCellEntry> {
        self.entries.get(cell_id)
    }

    pub fn iter(&self) -> impl Iterator<Item = (&CellId, &StashedCellEntry)> {
        self.entries.iter()
    }

    pub fn values(&self) -> impl Iterator<Item = &StashedCellEntry> {
        self.entries.values()
    }

    /// The numbers that each stored cell can still give out. They are not a part of what a
    /// cell's digest covers, so they can change while the cell is stored.
    pub(crate) fn ids_mut(&mut self) -> impl Iterator<Item = &mut sim_core::CellIds> {
        (self.entries.values_mut()).map(|entry| &mut entry.sources.ids)
    }

    pub fn insert(&mut self, entry: StashedCellEntry) -> Option<StashedCellEntry> {
        self.entries.insert(entry.cell_id, entry)
    }

    pub fn remove(&mut self, cell_id: &CellId) -> Option<StashedCellEntry> {
        self.entries.remove(cell_id)
    }

    /// Computes the universe stash digest in O(number of stashed cell digests) —
    /// NEVER re-encoding or decompressing any stashed cell (`S8`)!
    pub fn universe_digest(&self) -> [u8; 32] {
        let mut h = blake3::Hasher::new();
        h.update(b"kjk-inc-stash-v2\0");
        h.update(&(self.entries.len() as u32).to_le_bytes());
        let mut sources = Writer::default();
        for (&cid, entry) in &self.entries {
            h.update(&cid.0.to_le_bytes());
            h.update(&entry.digest);
            h.update(&entry.ids_end.to_le_bytes());
            entry.sources.encode(&mut sources);
        }
        h.update(&sources.0);
        *h.finalize().as_bytes()
    }

    /// Highest `ids_end` watermark across all stashed cells.
    pub fn ids_end(&self) -> u32 {
        self.entries.values().map(|e| e.ids_end).max().unwrap_or(0)
    }

    pub(crate) fn encode(&self, out: &mut Writer) {
        out.u32(self.entries.len() as u32);
        for entry in self.entries.values() {
            entry.encode_wire(out);
        }
    }

    pub(crate) fn decode(input: &mut Reader<'_>) -> Result<Self, DecodeError> {
        let count = input.u32()? as usize;
        let mut entries = BTreeMap::new();
        for _ in 0..count {
            let at = input.at();
            let entry = StashedCellEntry::decode_wire(input)?;
            if entries.insert(entry.cell_id, entry).is_some() {
                return Err(input.invalid("stored cell (it is there twice)", at));
            }
        }
        Ok(Self { entries })
    }
}

pub(crate) fn encode_cell_frame(frame: &CellFrame, out: &mut Writer) {
    out.u32(frame.id.0);
    match frame.parent {
        Some(p) => {
            out.u8(1);
            out.u32(p.0);
        }
        None => out.u8(0),
    }
    out.u8(frame.kind as u8);
    for mm in frame.origin_mm {
        out.u64(mm as u64);
    }
    for um in frame.origin_um {
        out.u16(um);
    }
    frame.rot.encode(out);
    match frame.motion {
        FrameMotion::Fixed => out.u8(0),
        FrameMotion::Anchored { cell, entity } => {
            out.u8(1);
            out.u32(cell.0);
            out.u32(entity.0);
        }
    }
    match frame.gravity {
        GravityField::ZeroG => out.u8(0),
        GravityField::Uniform { thousandths } => {
            out.u8(1);
            out.u16(thousandths);
        }
        GravityField::Radial {
            thousandths,
            radius_m,
        } => {
            out.u8(2);
            out.u16(thousandths);
            out.u32(radius_m);
        }
        GravityField::Spin {
            thousandths,
            radius_m,
        } => {
            out.u8(3);
            out.u16(thousandths);
            out.u32(radius_m);
        }
    }
    out.u8(frame.medium as u8);
    out.u8(frame.tier as u8);
    out.u8(frame.time as u8);
    out.u32(frame.rebase_count);
    for steps in frame.moved_steps {
        out.u32(steps as u32);
    }
    out.u8(u8::from(frame.forces.is_some()));
    if let Some(FrameForces { speeds_up, turns }) = frame.forces {
        for part in speeds_up.into_iter().chain(turns) {
            out.u32(part as u32);
        }
    }
}

pub(crate) fn decode_cell_frame(input: &mut Reader<'_>) -> Result<CellFrame, DecodeError> {
    let wrong = |what, at| DecodeError::Invalid {
        format: "CellFrame",
        what,
        at,
    };
    let at = input.at();
    let id = CellId(input.u32()?);
    let parent = match input.u8()? {
        0 => None,
        1 => Some(CellId(input.u32()?)),
        _ => return Err(wrong("parent tag", input.at())),
    };
    let kind = CellKind::from_u8(input.u8()?).ok_or_else(|| wrong("CellKind", input.at()))?;
    let origin_mm = [
        input.u64()? as i64,
        input.u64()? as i64,
        input.u64()? as i64,
    ];
    let origin_um = [input.u16()?, input.u16()?, input.u16()?];
    let rot = DetQuat::decode(input)?;
    let motion = match input.u8()? {
        0 => FrameMotion::Fixed,
        1 => FrameMotion::Anchored {
            cell: CellId(input.u32()?),
            entity: SimId(input.u32()?),
        },
        _ => return Err(wrong("FrameMotion", input.at())),
    };
    let gravity = match input.u8()? {
        0 => GravityField::ZeroG,
        1 => GravityField::Uniform {
            thousandths: input.u16()?,
        },
        2 => GravityField::Radial {
            thousandths: input.u16()?,
            radius_m: input.u32()?,
        },
        3 => GravityField::Spin {
            thousandths: input.u16()?,
            radius_m: input.u32()?,
        },
        _ => return Err(wrong("GravityField", input.at())),
    };
    let medium = Medium::from_u8(input.u8()?).ok_or_else(|| wrong("Medium", input.at()))?;
    let tier = Tier::from_u8(input.u8()?).ok_or_else(|| wrong("Tier", input.at()))?;
    let time = TimeRule::from_u8(input.u8()?).ok_or_else(|| wrong("TimeRule", input.at()))?;
    let rebase_count = input.u32()?;
    let moved_steps = [
        input.u32()? as i32,
        input.u32()? as i32,
        input.u32()? as i32,
    ];
    let forces = match input.u8()? {
        0 => None,
        1 => {
            let mut three = || -> Result<[i32; 3], DecodeError> {
                Ok([input.u32()?, input.u32()?, input.u32()?].map(|part| part as i32))
            };
            let (speeds_up, turns) = (three()?, three()?);
            Some(FrameForces { speeds_up, turns })
        }
        _ => return Err(wrong("FrameForces", input.at())),
    };
    let frame = CellFrame {
        id,
        parent,
        kind,
        origin_mm,
        origin_um,
        rot,
        motion,
        gravity,
        forces,
        medium,
        tier,
        time,
        rebase_count,
        moved_steps,
    };
    frame.checked().map_err(|broken| input.beyond(broken, at))
}
