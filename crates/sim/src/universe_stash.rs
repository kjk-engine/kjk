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

use sim_core::universe::{CellFrame, CellKind, FrameMotion, TimeRule};
use sim_core::{CellId, DecodeError, SimId};

use crate::cell_world::CellSources;
use crate::script::{CampaignScriptState, CellScriptState, State as ScriptState};
use crate::snapshot::Snapshot;
use crate::wire::{Reader, Versions, Writer};

/// One demoted cell's unified, LZ4-compressed, integrity-hashed stash record (`H2` / `M13` / `S14`).
#[derive(Clone, Debug)]
pub struct StashedCellEntry {
    pub cell_id: CellId,
    pub frame: CellFrame,
    pub module_name: String,
    /// The numbers it never gave out stay with it, so it can come back when the
    /// campaign has none left to lease.
    pub sources: CellSources,
    /// LZ4-compressed `(Snapshot || CellScriptState)` bytes (size-prepended).
    pub compressed_bytes: Arc<[u8]>,
    /// BLAKE3 digest of the uncompressed payload (computed once on demotion!).
    pub digest: [u8; 32],
    /// One past the highest `SimId` inside this stashed cell.
    pub ids_end: u32,
}

impl StashedCellEntry {
    /// Encodes, hashes, and LZ4-compresses ONLY this single cell (`O(1)` in total stashed cell count!).
    pub fn compress(
        cell_id: CellId,
        frame: CellFrame,
        module_name: String,
        snapshot: &Snapshot,
        cell_scripts: &CellScriptState,
        sources: CellSources,
    ) -> Self {
        let mut payload = Writer::default();
        // M5 (Opus review): record the wire format versions inside every stashed
        // cell so future format bumps decode historical stashes accurately.
        payload.u32(crate::snapshot::FORMAT);
        payload.u32(Versions::THIS_BUILD.save);
        payload.u32(Versions::THIS_BUILD.pack);
        // M4 (Opus review): strip the legacy campaign-wide `snapshot.stash` before
        // per-cell encoding so demotion stays strictly O(1) even with 45+ visited modules!
        let mut cell_snap = snapshot.clone();
        cell_snap.stash = crate::snapshot::Stash::default();
        let snap_bytes = cell_snap.encode();
        payload.section(&snap_bytes);
        // Encode unified `CellScriptState` by joining with a blank `CampaignScriptState`
        // so it uses the exact versioned `script::State` encoder (`M13`).
        let full_scripts =
            ScriptState::join_campaign_cell(CampaignScriptState::default(), cell_scripts.clone());
        let mut script_writer = Writer::default();
        full_scripts.encode(&mut script_writer);
        payload.section(&script_writer.0);

        let digest = *blake3::hash(&payload.0).as_bytes();
        let compressed = lz4_flex::compress_prepend_size(&payload.0);
        let ids_end = snapshot
            .entities
            .iter()
            .map(|e| e.id.0.saturating_add(1))
            .max()
            .unwrap_or(0);

        Self {
            cell_id,
            frame,
            module_name,
            sources,
            compressed_bytes: Arc::from(compressed.into_boxed_slice()),
            digest,
            ids_end,
        }
    }

    /// Decompresses, verifies BLAKE3 integrity, and restores `(Snapshot, CellScriptState)`.
    pub fn decompress(&self) -> Result<(Snapshot, CellScriptState), DecodeError> {
        let raw = lz4_flex::decompress_size_prepended(&self.compressed_bytes).map_err(|_| {
            DecodeError::Invalid {
                format: "StashedCellEntry",
                what: "lz4 payload",
                at: 0,
            }
        })?;
        let actual = *blake3::hash(&raw).as_bytes();
        if actual != self.digest {
            return Err(DecodeError::Invalid {
                format: "StashedCellEntry",
                what: "blake3 digest mismatch",
                at: 0,
            });
        }
        let mut r = Reader::new("StashedCellEntry", &raw).with_versions(Versions::THIS_BUILD);
        let snap_ver = r.u32()?;
        let save_ver = r.u32()?;
        let pack_ver = r.u32()?;
        let recorded_versions = Versions {
            save: save_ver,
            snapshot: snap_ver,
            pack: pack_ver,
            prerelease: None,
        };
        let snap_len = r.u32()? as usize;
        let snap_bytes = r.take(snap_len)?;
        let snapshot = Snapshot::decode(snap_bytes)?;
        let script_len = r.u32()? as usize;
        let script_bytes = r.take(script_len)?;
        let mut sr =
            Reader::new("StashedCellEntry.scripts", script_bytes).with_versions(recorded_versions);
        let script_state = ScriptState::decode(&mut sr)?;
        let (_, cell_scripts) = script_state.split_campaign_cell();
        r.finish()?;
        Ok((snapshot, cell_scripts))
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
    for v in frame.rot_reserved {
        out.u32(v as u32);
    }
    match frame.motion {
        FrameMotion::Fixed => out.u8(0),
        FrameMotion::Anchored { cell, entity } => {
            out.u8(1);
            out.u32(cell.0);
            out.u32(entity.0);
        }
    }
    out.u8(frame.time as u8);
    out.u32(frame.rebase_count);
    for steps in frame.moved_steps {
        out.u32(steps as u32);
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
    let rot_reserved = [
        input.u32()? as i32,
        input.u32()? as i32,
        input.u32()? as i32,
        input.u32()? as i32,
    ];
    let motion = match input.u8()? {
        0 => FrameMotion::Fixed,
        1 => FrameMotion::Anchored {
            cell: CellId(input.u32()?),
            entity: SimId(input.u32()?),
        },
        _ => return Err(wrong("FrameMotion", input.at())),
    };
    let time = TimeRule::from_u8(input.u8()?).ok_or_else(|| wrong("TimeRule", input.at()))?;
    let rebase_count = input.u32()?;
    let moved_steps = [
        input.u32()? as i32,
        input.u32()? as i32,
        input.u32()? as i32,
    ];
    let frame = CellFrame {
        id,
        parent,
        kind,
        origin_mm,
        rot_reserved,
        motion,
        time,
        rebase_count,
        moved_steps,
    };
    frame.checked().map_err(|broken| input.beyond(broken, at))
}
