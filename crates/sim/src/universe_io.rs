//! Seam 5 standalone `CellParts`, optional multi-cell `UniverseHead` save format,
//! `M9`/`S13` save downgrade & split-party refusal, and multi-cell `.kjkr`
//! (`UniverseRecording`) with per-cell Step 3 received-result stream (`M10`).

use std::collections::{BTreeMap, BTreeSet};

use sim_core::universe::{
    CampaignIdAllocator, CellFrame, CrossingEntry, IdLeaseBlock, LeaseCounterKind, PortalSpec,
    UniverseMode,
};
use sim_core::{CellId, DecodeError, SimId, SimRng, SnapshotHash};
use sim_world::Streams;

use crate::cell_world::CellWorld;
use crate::input::{Seat, TickInput};
use crate::script::{CampaignScriptState, CellScriptState, State as ScriptState};
use crate::snapshot::{Kind, Snapshot};
use crate::universe::Universe;
use crate::universe_stash::{
    IncrementalStash, StashedCellEntry, decode_cell_frame, encode_cell_frame,
};
use crate::wire::{Reader, Versions, Writer};
use crate::world::{Level, StepReason, WorldConfig};

const CELL_PARTS_MAGIC: &[u8; 4] = b"KJKC";
pub const CELL_PARTS_FORMAT: u32 = 1;

const UNIVERSE_HEAD_MAGIC: &[u8; 4] = b"KJKU";
pub const UNIVERSE_HEAD_FORMAT: u32 = 1;

const UNIVERSE_REC_MAGIC: &[u8; 4] = b"KJRU";
pub const UNIVERSE_REC_FORMAT: u32 = 1;

/// Standalone per-cell checkpoint/save unit (`Seam 5` / `M4-13`).
///
/// Carries its own format version, BLAKE3 integrity digest, persisted `Streams`
/// (`S14`), ECS [`Snapshot`], and [`CellScriptState`], so any single cell can be
/// checkpointed, dropped, and restored independently.
#[derive(Clone, Debug)]
pub struct CellParts {
    pub cell_id: CellId,
    pub frame: CellFrame,
    pub shared_rng: SimRng,
    pub authority_rng: SimRng,
    pub snapshot_bytes: Vec<u8>,
    pub cell_scripts_bytes: Vec<u8>,
    pub digest: [u8; 32],
}

impl CellParts {
    /// Captures a standalone [`CellParts`] checkpoint from a live [`CellWorld`].
    pub fn from_cell(cell: &mut CellWorld, frame: CellFrame) -> Self {
        let cell_id = cell.cell_id();
        // M4 (Opus review): strip legacy campaign-wide `stash` so each CellParts stays O(1)!
        let mut snap = cell.snapshot();
        snap.stash = crate::snapshot::Stash::default();
        let snapshot_bytes = snap.encode();
        let (_, cell_scripts) = cell.split_script_state();
        let full_scripts =
            ScriptState::join_campaign_cell(CampaignScriptState::default(), cell_scripts);
        let mut sw = Writer::default();
        full_scripts.encode(&mut sw);
        let cell_scripts_bytes = sw.0;
        let streams = cell.sim().world.resource::<Streams>();
        let (shared_rng, authority_rng) = (streams.shared, streams.authority);
        let digest = Self::compute_digest(
            cell_id,
            &frame,
            &shared_rng,
            &authority_rng,
            &snapshot_bytes,
            &cell_scripts_bytes,
        );
        Self {
            cell_id,
            frame,
            shared_rng,
            authority_rng,
            snapshot_bytes,
            cell_scripts_bytes,
            digest,
        }
    }

    fn compute_digest(
        cell_id: CellId,
        frame: &CellFrame,
        shared_rng: &SimRng,
        authority_rng: &SimRng,
        snapshot_bytes: &[u8],
        cell_scripts_bytes: &[u8],
    ) -> [u8; 32] {
        let mut w = Writer::default();
        w.u32(cell_id.0);
        encode_cell_frame(frame, &mut w);
        shared_rng.encode(&mut w);
        authority_rng.encode(&mut w);
        w.section(snapshot_bytes);
        w.section(cell_scripts_bytes);
        *blake3::hash(&w.0).as_bytes()
    }

    /// Encodes this [`CellParts`] with magic header, version, and BLAKE3 digest.
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Writer::default();
        out.bytes(CELL_PARTS_MAGIC);
        out.u32(CELL_PARTS_FORMAT);
        self.encode_body(&mut out);
        out.0
    }

    pub(crate) fn encode_body(&self, out: &mut Writer) {
        out.u32(self.cell_id.0);
        encode_cell_frame(&self.frame, out);
        self.shared_rng.encode(out);
        self.authority_rng.encode(out);
        out.bytes(&self.digest);
        out.section(&self.snapshot_bytes);
        out.section(&self.cell_scripts_bytes);
    }

    /// Decodes a standalone [`CellParts`] and verifies its BLAKE3 integrity digest.
    pub fn decode(bytes: &[u8]) -> Result<Self, DecodeError> {
        let mut r = Reader::new("CellParts", bytes).with_versions(Versions::THIS_BUILD);
        r.header(CELL_PARTS_MAGIC, CELL_PARTS_FORMAT)?;
        let parts = Self::decode_body(&mut r)?;
        r.finish()?;
        Ok(parts)
    }

    pub(crate) fn decode_body(r: &mut Reader<'_>) -> Result<Self, DecodeError> {
        let cell_id = CellId(r.u32()?);
        let frame = decode_cell_frame(r)?;
        let shared_rng = SimRng::decode(r)?;
        let authority_rng = SimRng::decode(r)?;
        let digest: [u8; 32] = r.take(32)?.try_into().expect("32 bytes");
        let snap_len = r.u32()? as usize;
        let snapshot_bytes = r.take(snap_len)?.to_vec();
        let sc_len = r.u32()? as usize;
        let cell_scripts_bytes = r.take(sc_len)?.to_vec();
        let expected = Self::compute_digest(
            cell_id,
            &frame,
            &shared_rng,
            &authority_rng,
            &snapshot_bytes,
            &cell_scripts_bytes,
        );
        if expected != digest {
            return Err(DecodeError::Invalid {
                format: "CellParts",
                what: "blake3 digest mismatch",
                at: 0,
            });
        }
        Ok(Self {
            cell_id,
            frame,
            shared_rng,
            authority_rng,
            snapshot_bytes,
            cell_scripts_bytes,
            digest,
        })
    }

    /// Decodes the embedded [`Snapshot`] and [`CellScriptState`].
    pub fn decode_state(&self) -> Result<(Snapshot, CellScriptState), DecodeError> {
        let snapshot = Snapshot::decode(&self.snapshot_bytes)?;
        let mut sr = Reader::new("CellParts.scripts", &self.cell_scripts_bytes)
            .with_versions(Versions::THIS_BUILD);
        let full_scripts = ScriptState::decode(&mut sr)?;
        let (_, cell_scripts) = full_scripts.split_campaign_cell();
        Ok((snapshot, cell_scripts))
    }
}

/// Optional multi-cell save envelope (`Seam 5` / `M4-2` / `M4-12` / `S13`).
///
/// Completely omitted in `UniverseMode::SingleCell` so single-cell saves remain
/// 100% classic!
#[derive(Clone, Debug)]
pub struct UniverseHead {
    pub mode: UniverseMode,
    pub universe_seed: u64,
    pub primary_cell: CellId,
    pub tick: u64,
    pub time_ms: u64,
    pub paused_by: Option<Seat>,
    pub lost: Option<u64>,
    pub next_entity_id: u32,
    pub next_item_id: u32,
    pub next_effect_id: u32,
    pub next_deferred_order: u64,
    pub lease_log: Vec<IdLeaseBlock>,
    pub frames: BTreeMap<CellId, CellFrame>,
    pub portals: Vec<PortalSpec>,
    pub campaign_scripts_bytes: Vec<u8>,
    pub active_cells: BTreeMap<CellId, CellParts>,
    pub stashed: IncrementalStash,
}

impl UniverseHead {
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Writer::default();
        out.bytes(UNIVERSE_HEAD_MAGIC);
        out.u32(UNIVERSE_HEAD_FORMAT);
        self.encode_body(&mut out);
        out.0
    }

    pub(crate) fn encode_body(&self, out: &mut Writer) {
        match self.mode {
            UniverseMode::SingleCell => {
                out.u8(0);
                out.u8(1);
            }
            UniverseMode::MultiCell { max_active_cells } => {
                out.u8(1);
                out.u8(max_active_cells);
            }
        }
        out.u64(self.universe_seed);
        out.u32(self.primary_cell.0);
        out.u64(self.tick);
        out.u64(self.time_ms);
        match self.paused_by {
            Some(s) => {
                out.u8(1);
                out.u8(s.0);
            }
            None => out.u8(0),
        }
        match self.lost {
            Some(ms) => {
                out.u8(1);
                out.u64(ms);
            }
            None => out.u8(0),
        }
        out.u32(self.next_entity_id);
        out.u32(self.next_item_id);
        out.u32(self.next_effect_id);
        out.u64(self.next_deferred_order);
        out.u32(self.lease_log.len() as u32);
        for blk in &self.lease_log {
            out.u32(blk.cell.0);
            out.u8(blk.kind as u8);
            out.u64(blk.start);
            out.u64(blk.end_exclusive);
        }

        out.u32(self.frames.len() as u32);
        for frame in self.frames.values() {
            encode_cell_frame(frame, out);
        }

        out.u32(self.portals.len() as u32);
        for p in &self.portals {
            encode_portal_spec(p, out);
        }

        out.section(&self.campaign_scripts_bytes);

        out.u32(self.active_cells.len() as u32);
        for parts in self.active_cells.values() {
            parts.encode_body(out);
        }

        self.stashed.encode(out);
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, DecodeError> {
        let mut r = Reader::new("UniverseHead", bytes).with_versions(Versions::THIS_BUILD);
        r.header(UNIVERSE_HEAD_MAGIC, UNIVERSE_HEAD_FORMAT)?;
        let head = Self::decode_body(&mut r)?;
        r.finish()?;
        Ok(head)
    }

    pub(crate) fn decode_body(r: &mut Reader<'_>) -> Result<Self, DecodeError> {
        let mode_tag = r.u8()?;
        let max_active = r.u8()?;
        let mode = match mode_tag {
            0 => UniverseMode::SingleCell,
            1 => UniverseMode::multi_cell(max_active),
            _ => {
                return Err(DecodeError::Invalid {
                    format: "UniverseHead",
                    what: "UniverseMode",
                    at: r.at(),
                });
            }
        };
        let universe_seed = r.u64()?;
        let primary_cell = CellId(r.u32()?);
        let tick = r.u64()?;
        let time_ms = r.u64()?;
        let paused_by = match r.u8()? {
            0 => None,
            1 => Some(Seat(r.u8()?)),
            _ => {
                return Err(DecodeError::Invalid {
                    format: "UniverseHead",
                    what: "paused_by",
                    at: r.at(),
                });
            }
        };
        let lost = match r.u8()? {
            0 => None,
            1 => Some(r.u64()?),
            _ => {
                return Err(DecodeError::Invalid {
                    format: "UniverseHead",
                    what: "lost",
                    at: r.at(),
                });
            }
        };
        let next_entity_id = r.u32()?;
        let next_item_id = r.u32()?;
        let next_effect_id = r.u32()?;
        let next_deferred_order = r.u64()?;
        let lease_count = r.u32()? as usize;
        // M5 (Opus review): bound allocation count by remaining wire bytes (21 bytes/entry).
        if lease_count > r.remaining() / 21 {
            return Err(DecodeError::Invalid {
                format: "UniverseHead",
                what: "lease_count exceeds remaining bytes",
                at: r.at(),
            });
        }
        let mut lease_log = Vec::with_capacity(lease_count);
        for _ in 0..lease_count {
            let cell = CellId(r.u32()?);
            let kind = match r.u8()? {
                0 => LeaseCounterKind::EntityId,
                1 => LeaseCounterKind::ItemId,
                2 => LeaseCounterKind::EffectId,
                3 => LeaseCounterKind::DeferredOrder,
                _ => {
                    return Err(DecodeError::Invalid {
                        format: "UniverseHead",
                        what: "LeaseCounterKind",
                        at: r.at(),
                    });
                }
            };
            let start = r.u64()?;
            let end_exclusive = r.u64()?;
            lease_log.push(IdLeaseBlock {
                cell,
                kind,
                start,
                end_exclusive,
            });
        }

        let frame_count = r.u32()? as usize;
        let mut frames = BTreeMap::new();
        for _ in 0..frame_count {
            let f = decode_cell_frame(r)?;
            frames.insert(f.id, f);
        }

        let portal_count = r.u32()? as usize;
        if portal_count > r.remaining() / 24 {
            return Err(DecodeError::Invalid {
                format: "UniverseHead",
                what: "portal_count exceeds remaining bytes",
                at: r.at(),
            });
        }
        let mut portals = Vec::with_capacity(portal_count);
        for _ in 0..portal_count {
            portals.push(decode_portal_spec(r)?);
        }

        let cs_len = r.u32()? as usize;
        let campaign_scripts_bytes = r.take(cs_len)?.to_vec();

        let active_count = r.u32()? as usize;
        let mut active_cells = BTreeMap::new();
        for _ in 0..active_count {
            let parts = CellParts::decode_body(r)?;
            active_cells.insert(parts.cell_id, parts);
        }

        let stashed = IncrementalStash::decode(r)?;
        Ok(Self {
            mode,
            universe_seed,
            primary_cell,
            tick,
            time_ms,
            paused_by,
            lost,
            next_entity_id,
            next_item_id,
            next_effect_id,
            next_deferred_order,
            lease_log,
            frames,
            portals,
            campaign_scripts_bytes,
            active_cells,
            stashed,
        })
    }
}

/// Policy controlling how [`Universe::from_head`] handles incompatible mods on load (`M9` / `S13`).
#[derive(Clone, Debug)]
pub struct UniverseLoadPolicy {
    pub compatible_mods_ok: bool,
    pub incompatible_mods: Vec<String>,
    /// When `true`, permits gathering a split party into `primary_cell` and
    /// downgrading to `SingleCell` if an incompatible mod is active.
    pub allow_gather_downgrade: bool,
}

impl Default for UniverseLoadPolicy {
    fn default() -> Self {
        Self {
            compatible_mods_ok: true,
            incompatible_mods: Vec::new(),
            allow_gather_downgrade: false,
        }
    }
}

/// Successful multi-cell save load result (with optional diagnostic notice on downgrade).
pub struct UniverseLoadOutcome {
    pub universe: Universe,
    pub downgraded_notice: Option<String>,
}

/// Errors returned when loading a [`UniverseHead`] (`M9` / `S13`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UniverseLoadError {
    Decode(DecodeError),
    Install(String),
    SplitPartyIncompatibleMods {
        incompatible_mods: Vec<String>,
        occupied_cells: Vec<CellId>,
    },
}

impl std::fmt::Display for UniverseLoadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            UniverseLoadError::Decode(e) => write!(f, "decode error: {e}"),
            UniverseLoadError::Install(e) => write!(f, "install error: {e}"),
            UniverseLoadError::SplitPartyIncompatibleMods {
                incompatible_mods,
                occupied_cells,
            } => write!(
                f,
                "cannot load split-party MultiCell save (seats in {occupied_cells:?}) with incompatible mod(s): {}",
                incompatible_mods.join(", ")
            ),
        }
    }
}

impl std::error::Error for UniverseLoadError {}

/// Recorded tick-boundary cell activation or demotion (`B4` / `S9` / `M4-15`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RecordedCellLifecycle {
    ActivateCell {
        cell: CellId,
        frame: CellFrame,
        digest: [u8; 32],
    },
    DemoteCell {
        cell: CellId,
        digest: [u8; 32],
    },
}

/// Per-cell Step 3 received-result stream (`M10` / `M4-12`): lets any single cell
/// be replayed in isolation without re-stepping its neighbor cells!
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CellStep3Delta {
    pub cell_id: CellId,
    pub cell_hash: SnapshotHash,
    pub inbound_crossings: Vec<CrossingEntry>,
    pub outbound_crossings: Vec<CrossingEntry>,
}

/// One tick of a multi-cell `.kjkr` recording (`Seam 5` / `M10` / `S9`).
#[derive(Clone, Debug)]
pub struct UniverseRecordedTick {
    pub tick: u64,
    pub msec: u32,
    pub input: TickInput,
    pub lifecycle: Vec<RecordedCellLifecycle>,
    pub step3_deltas: BTreeMap<CellId, CellStep3Delta>,
    pub universe_hash: SnapshotHash,
}

/// Complete multi-cell `.kjkr` recording (`UniverseHead` + per-tick inputs,
/// recorded lifecycle actions, Step 3 received-result deltas, and verification hashes).
#[derive(Clone, Debug)]
pub struct UniverseRecording {
    pub initial_head: UniverseHead,
    pub ticks: Vec<UniverseRecordedTick>,
}

impl UniverseRecording {
    pub fn start(universe: &mut Universe) -> Self {
        Self {
            initial_head: universe.to_head(),
            ticks: Vec::new(),
        }
    }

    /// Records one completed tick alongside any lifecycle actions that occurred
    /// before/during that tick.
    pub fn push_tick(
        &mut self,
        tick: u64,
        msec: u32,
        input: TickInput,
        lifecycle: Vec<RecordedCellLifecycle>,
        step: &crate::universe::UniverseStep,
    ) {
        let mut step3_deltas = BTreeMap::new();
        for (&cid, snap) in &step.snapshots {
            let inbound_crossings = step
                .crossings
                .iter()
                .copied()
                .filter(|c| c.target_cell == cid)
                .collect();
            let outbound_crossings = step
                .crossings
                .iter()
                .copied()
                .filter(|c| c.source_cell == cid)
                .collect();
            step3_deltas.insert(
                cid,
                CellStep3Delta {
                    cell_id: cid,
                    cell_hash: snap.hash(),
                    inbound_crossings,
                    outbound_crossings,
                },
            );
        }
        self.ticks.push(UniverseRecordedTick {
            tick,
            msec,
            input,
            lifecycle,
            step3_deltas,
            universe_hash: step.universe_hash,
        });
    }

    pub fn encode(&self) -> Vec<u8> {
        let mut out = Writer::default();
        out.bytes(UNIVERSE_REC_MAGIC);
        out.u32(UNIVERSE_REC_FORMAT);
        self.initial_head.encode_body(&mut out);
        out.u32(self.ticks.len() as u32);
        for t in &self.ticks {
            out.u64(t.tick);
            out.u32(t.msec);
            t.input.encode(&mut out);
            out.u32(t.lifecycle.len() as u32);
            for lc in &t.lifecycle {
                match lc {
                    RecordedCellLifecycle::ActivateCell {
                        cell,
                        frame,
                        digest,
                    } => {
                        out.u8(1);
                        out.u32(cell.0);
                        encode_cell_frame(frame, &mut out);
                        out.bytes(digest);
                    }
                    RecordedCellLifecycle::DemoteCell { cell, digest } => {
                        out.u8(2);
                        out.u32(cell.0);
                        out.bytes(digest);
                    }
                }
            }
            out.u32(t.step3_deltas.len() as u32);
            for d in t.step3_deltas.values() {
                out.u32(d.cell_id.0);
                out.bytes(&d.cell_hash.0);
                out.u32(d.inbound_crossings.len() as u32);
                for c in &d.inbound_crossings {
                    encode_crossing(c, &mut out);
                }
                out.u32(d.outbound_crossings.len() as u32);
                for c in &d.outbound_crossings {
                    encode_crossing(c, &mut out);
                }
            }
            out.bytes(&t.universe_hash.0);
        }
        out.0
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, DecodeError> {
        let mut r = Reader::new("UniverseRecording", bytes).with_versions(Versions::THIS_BUILD);
        r.header(UNIVERSE_REC_MAGIC, UNIVERSE_REC_FORMAT)?;
        let initial_head = UniverseHead::decode_body(&mut r)?;
        let tick_count = r.u32()? as usize;
        let mut ticks = Vec::with_capacity(tick_count);
        for _ in 0..tick_count {
            let tick = r.u64()?;
            let msec = r.u32()?;
            let input = TickInput::decode(&mut r)?;
            let lc_count = r.u32()? as usize;
            let mut lifecycle = Vec::with_capacity(lc_count);
            for _ in 0..lc_count {
                match r.u8()? {
                    1 => {
                        let cell = CellId(r.u32()?);
                        let frame = decode_cell_frame(&mut r)?;
                        let digest: [u8; 32] = r.take(32)?.try_into().expect("32 bytes");
                        lifecycle.push(RecordedCellLifecycle::ActivateCell {
                            cell,
                            frame,
                            digest,
                        });
                    }
                    2 => {
                        let cell = CellId(r.u32()?);
                        let digest: [u8; 32] = r.take(32)?.try_into().expect("32 bytes");
                        lifecycle.push(RecordedCellLifecycle::DemoteCell { cell, digest });
                    }
                    _ => {
                        return Err(DecodeError::Invalid {
                            format: "UniverseRecording",
                            what: "RecordedCellLifecycle",
                            at: r.at(),
                        });
                    }
                }
            }
            let delta_count = r.u32()? as usize;
            let mut step3_deltas = BTreeMap::new();
            for _ in 0..delta_count {
                let cell_id = CellId(r.u32()?);
                let cell_hash = SnapshotHash(r.take(32)?.try_into().expect("32 bytes"));
                let in_n = r.u32()? as usize;
                let mut inbound_crossings = Vec::with_capacity(in_n);
                for _ in 0..in_n {
                    inbound_crossings.push(decode_crossing(&mut r)?);
                }
                let out_n = r.u32()? as usize;
                let mut outbound_crossings = Vec::with_capacity(out_n);
                for _ in 0..out_n {
                    outbound_crossings.push(decode_crossing(&mut r)?);
                }
                step3_deltas.insert(
                    cell_id,
                    CellStep3Delta {
                        cell_id,
                        cell_hash,
                        inbound_crossings,
                        outbound_crossings,
                    },
                );
            }
            let universe_hash = SnapshotHash(r.take(32)?.try_into().expect("32 bytes"));
            ticks.push(UniverseRecordedTick {
                tick,
                msec,
                input,
                lifecycle,
                step3_deltas,
                universe_hash,
            });
        }
        r.finish()?;
        Ok(Self {
            initial_head,
            ticks,
        })
    }

    /// Replays every recorded tick (honoring the persisted `UniverseMode` &
    /// recorded `ActivateCell`/`DemoteCell` actions regardless of replay machine
    /// hardware tier — `S9`!) and verifies bit-identical `universe_hash` on every tick.
    pub fn replay<F>(&self, mut level_for_cell: F) -> Result<Universe, String>
    where
        F: FnMut(CellId) -> Level,
    {
        let outcome = Universe::from_head(
            &self.initial_head,
            &mut level_for_cell,
            UniverseLoadPolicy::default(),
        )
        .map_err(|e| e.to_string())?;
        let mut universe = outcome.universe;
        for rec in &self.ticks {
            for lc in &rec.lifecycle {
                match lc {
                    RecordedCellLifecycle::ActivateCell { cell, frame, .. } => {
                        let lvl = level_for_cell(*cell);
                        universe.activate_cell(*cell, *frame, lvl, WorldConfig::one_seat())?;
                    }
                    RecordedCellLifecycle::DemoteCell { cell, .. } => {
                        universe.demote_cell(*cell)?;
                    }
                }
            }
            let step = universe.step(rec.tick, &rec.input, rec.msec, StepReason::Replay);
            if step.universe_hash != rec.universe_hash {
                return Err(format!(
                    "replay divergence at tick {}: expected {:?}, got {:?}",
                    rec.tick, rec.universe_hash, step.universe_hash
                ));
            }
        }
        Ok(universe)
    }

    /// Isolated single-cell replay (`M10` / `M4-12`): replays ONLY `cell_id`
    /// without activating or stepping any neighbor cells, checking every
    /// crossing-free tick's hash against its recorded `CellStep3Delta::cell_hash`!
    pub fn replay_single_cell_isolated(
        &self,
        cell_id: CellId,
        level: Level,
    ) -> Result<usize, String> {
        let parts = self
            .initial_head
            .active_cells
            .get(&cell_id)
            .ok_or_else(|| format!("cell {cell_id:?} not active in initial_head"))?;
        let (snap, cell_scripts) = parts.decode_state().map_err(|e| e.to_string())?;
        let mut cell =
            CellWorld::from_snapshot(cell_id, &snap, level).map_err(|e| e.to_string())?;
        {
            let world = &mut cell.sim_mut().world;
            let mut streams = world.resource_mut::<Streams>();
            streams.shared = parts.shared_rng;
            streams.authority = parts.authority_rng;
            let mut sr = Reader::new(
                "UniverseHead.campaign_scripts",
                &self.initial_head.campaign_scripts_bytes,
            )
            .with_versions(Versions::THIS_BUILD);
            let camp_full = ScriptState::decode(&mut sr).map_err(|e| e.to_string())?;
            let (camp_scripts, _) = camp_full.split_campaign_cell();
            world.resource_mut::<crate::world::scripts::Scripts>().state =
                ScriptState::join_campaign_cell(camp_scripts, cell_scripts);
        }

        let mut verified = 0usize;
        for rec in &self.ticks {
            let Some(delta) = rec.step3_deltas.get(&cell_id) else {
                break;
            };
            if !delta.inbound_crossings.is_empty() || !delta.outbound_crossings.is_empty() {
                // Stop isolated crossing-free check at crossing boundaries (full replay verifies crossings).
                break;
            }
            let snap = cell.step(rec.tick, &rec.input, rec.msec, StepReason::Replay);
            if snap.hash() != delta.cell_hash {
                return Err(format!(
                    "isolated replay divergence for {cell_id:?} at tick {}",
                    rec.tick
                ));
            }
            verified += 1;
        }
        Ok(verified)
    }
}

impl Universe {
    /// Captures a standalone [`CellParts`] checkpoint for an active cell (`M4-13`).
    pub fn checkpoint_cell(&mut self, cell_id: CellId) -> Option<CellParts> {
        let frame = self
            .frames()
            .get(&cell_id)
            .copied()
            .unwrap_or_else(|| CellFrame::root(cell_id));
        let cell = self.cell_mut(cell_id)?;
        Some(CellParts::from_cell(cell, frame))
    }

    /// Restores a standalone [`CellParts`] checkpoint directly into this universe (`M4-13`).
    pub fn restore_cell_checkpoint(
        &mut self,
        parts: &CellParts,
        level: Level,
    ) -> Result<(), String> {
        let (snap, cell_scripts) = parts.decode_state().map_err(|e| e.to_string())?;
        let mut cell =
            CellWorld::from_snapshot(parts.cell_id, &snap, level).map_err(|e| e.to_string())?;
        {
            let world = &mut cell.sim_mut().world;
            let mut streams = world.resource_mut::<Streams>();
            streams.shared = parts.shared_rng;
            streams.authority = parts.authority_rng;
            world.resource_mut::<crate::world::scripts::Scripts>().state =
                ScriptState::join_campaign_cell(self.campaign().scripts.clone(), cell_scripts);
        }
        cell.apply_campaign(self.campaign());
        self.insert_restored_cell(parts.cell_id, parts.frame, cell);
        Ok(())
    }

    /// Builds a [`UniverseHead`] snapshot of the full universe (`Seam 5`).
    pub fn to_head(&mut self) -> UniverseHead {
        let mut active_cells = BTreeMap::new();
        let active_ids = self.active_cell_ids();
        for cid in active_ids {
            if let Some(parts) = self.checkpoint_cell(cid) {
                active_cells.insert(cid, parts);
            }
        }
        let full_camp = ScriptState::join_campaign_cell(
            self.campaign().scripts.clone(),
            CellScriptState::default(),
        );
        let mut cw = Writer::default();
        full_camp.encode(&mut cw);
        let alloc = self.id_allocator();
        UniverseHead {
            mode: self.mode(),
            universe_seed: self.universe_seed(),
            primary_cell: self.primary_cell(),
            tick: self.campaign().clock.tick,
            time_ms: self.campaign().clock.time_ms,
            paused_by: self.campaign().paused_by,
            lost: self.campaign().lost,
            next_entity_id: alloc.highest_leased_entity_id(),
            next_item_id: alloc.next_item_id(),
            next_effect_id: alloc.next_effect_id(),
            next_deferred_order: alloc.next_deferred_order(),
            lease_log: alloc.lease_log.clone(),
            frames: self.frames().clone(),
            portals: self.portals().to_vec(),
            campaign_scripts_bytes: cw.0,
            active_cells,
            stashed: self.incremental_stash().clone(),
        }
    }

    /// Encodes the optional multi-cell [`UniverseHead`]; returns `None` in
    /// `UniverseMode::SingleCell` so single-cell saves stay 100% classic (`M4-2`).
    pub fn encode_multi_cell_head(&mut self) -> Option<Vec<u8>> {
        if !self.mode().is_multi_cell() {
            return None;
        }
        Some(self.to_head().encode())
    }

    /// Restores a [`Universe`] from a [`UniverseHead`], enforcing the `M9` / `S13`
    /// save downgrade & split-party refusal rule when incompatible mods are active.
    pub fn from_head<F>(
        head: &UniverseHead,
        mut level_for_cell: F,
        policy: UniverseLoadPolicy,
    ) -> Result<UniverseLoadOutcome, UniverseLoadError>
    where
        F: FnMut(CellId) -> Level,
    {
        // Decode all active cells first to inspect live seat placement for `M9`/`S13`.
        let mut decoded_cells: BTreeMap<CellId, (Snapshot, CellScriptState, &CellParts)> =
            BTreeMap::new();
        let mut seat_cells: BTreeMap<Seat, CellId> = BTreeMap::new();
        for (&cid, parts) in &head.active_cells {
            let (snap, cs) = parts.decode_state().map_err(UniverseLoadError::Decode)?;
            for ent in &snap.entities {
                if let Kind::Avatar(seat) = ent.kind {
                    seat_cells.insert(seat, cid);
                }
            }
            decoded_cells.insert(cid, (snap, cs, parts));
        }

        let occupied_set: BTreeSet<CellId> = seat_cells.values().copied().collect();
        let occupied_cells: Vec<CellId> = occupied_set.iter().copied().collect();
        let needs_downgrade = head.mode.is_multi_cell() && !policy.compatible_mods_ok;
        let split_party =
            occupied_cells.len() > 1 || occupied_cells.iter().any(|&c| c != head.primary_cell);

        if needs_downgrade && split_party && !policy.allow_gather_downgrade {
            return Err(UniverseLoadError::SplitPartyIncompatibleMods {
                incompatible_mods: policy.incompatible_mods,
                occupied_cells,
            });
        }

        // Decode CampaignScriptState.
        let mut sr = Reader::new(
            "UniverseHead.campaign_scripts",
            &head.campaign_scripts_bytes,
        )
        .with_versions(Versions::THIS_BUILD);
        let camp_full = ScriptState::decode(&mut sr).map_err(UniverseLoadError::Decode)?;
        let (camp_scripts, _) = camp_full.split_campaign_cell();

        // Build primary cell first.
        let (primary_snap, primary_cs, primary_parts) =
            decoded_cells.remove(&head.primary_cell).ok_or_else(|| {
                UniverseLoadError::Install(format!(
                    "primary cell {:?} missing from UniverseHead",
                    head.primary_cell
                ))
            })?;
        let mut primary_cell = CellWorld::from_snapshot(
            head.primary_cell,
            &primary_snap,
            level_for_cell(head.primary_cell),
        )
        .map_err(|e| UniverseLoadError::Install(e.to_string()))?;
        {
            let world = &mut primary_cell.sim_mut().world;
            let mut streams = world.resource_mut::<Streams>();
            streams.shared = primary_parts.shared_rng;
            streams.authority = primary_parts.authority_rng;
            world.resource_mut::<crate::world::scripts::Scripts>().state =
                ScriptState::join_campaign_cell(camp_scripts.clone(), primary_cs);
        }

        let mut universe = Universe::from_single_cell(primary_cell, head.universe_seed);
        universe.set_mode(if needs_downgrade {
            UniverseMode::SingleCell
        } else {
            head.mode
        });
        universe.campaign_mut().clock.tick = head.tick;
        universe.campaign_mut().clock.time_ms = head.time_ms;
        universe.campaign_mut().paused_by = head.paused_by;
        universe.campaign_mut().lost = head.lost;
        universe.campaign_mut().scripts = camp_scripts.clone();
        let mut alloc = CampaignIdAllocator::new(
            head.next_entity_id,
            head.next_item_id,
            head.next_effect_id,
            head.next_deferred_order,
        );
        alloc.lease_log = head.lease_log.clone();
        universe.replace_allocator(alloc);
        universe.replace_frames_and_portals(head.frames.clone(), head.portals.clone());
        universe.replace_incremental_stash(head.stashed.clone());

        // Restore remaining active cells, or collapse/gather them on `M9`/`S13` downgrade!
        let mut downgraded_notice = None;
        if needs_downgrade {
            // Temporarily mount non-primary cells only if gathering split seats into primary.
            for (cid, (snap, cs, parts)) in decoded_cells {
                let has_seats = snap
                    .entities
                    .iter()
                    .any(|e| matches!(e.kind, Kind::Avatar(_)));
                if has_seats && policy.allow_gather_downgrade {
                    let mut tmp = CellWorld::from_snapshot(cid, &snap, level_for_cell(cid))
                        .map_err(|e| UniverseLoadError::Install(e.to_string()))?;
                    {
                        let world = &mut tmp.sim_mut().world;
                        let mut streams = world.resource_mut::<Streams>();
                        streams.shared = parts.shared_rng;
                        streams.authority = parts.authority_rng;
                        world.resource_mut::<crate::world::scripts::Scripts>().state =
                            ScriptState::join_campaign_cell(camp_scripts.clone(), cs);
                    }
                    universe.insert_restored_cell(cid, parts.frame, tmp);
                    let seat_ids: Vec<SimId> = snap
                        .entities
                        .iter()
                        .filter(|e| matches!(e.kind, Kind::Avatar(_)))
                        .map(|e| e.id)
                        .collect();
                    for sid in seat_ids {
                        let _ = universe.rehome_entity(sid, cid, head.primary_cell);
                    }
                    let _ = universe.demote_cell(cid);
                } else {
                    let entry = StashedCellEntry::compress(
                        cid,
                        parts.frame,
                        String::new(),
                        &snap,
                        &cs,
                        parts.shared_rng,
                        parts.authority_rng,
                    );
                    universe.incremental_stash_mut().insert(entry);
                }
            }
            let mods = if policy.incompatible_mods.is_empty() {
                "an untagged mod".to_string()
            } else {
                policy.incompatible_mods.join(", ")
            };
            downgraded_notice = Some(format!(
                "Downgraded MultiCell save to SingleCell due to incompatible mod(s): {mods}"
            ));
        } else {
            for (cid, (snap, cs, parts)) in decoded_cells {
                let mut cell = CellWorld::from_snapshot(cid, &snap, level_for_cell(cid))
                    .map_err(|e| UniverseLoadError::Install(e.to_string()))?;
                {
                    let world = &mut cell.sim_mut().world;
                    let mut streams = world.resource_mut::<Streams>();
                    streams.shared = parts.shared_rng;
                    streams.authority = parts.authority_rng;
                    world.resource_mut::<crate::world::scripts::Scripts>().state =
                        ScriptState::join_campaign_cell(camp_scripts.clone(), cs);
                }
                cell.apply_campaign(universe.campaign());
                universe.insert_restored_cell(cid, parts.frame, cell);
            }
        }

        universe.rebuild_entity_index();
        Ok(UniverseLoadOutcome {
            universe,
            downgraded_notice,
        })
    }
}

fn encode_portal_spec(p: &PortalSpec, out: &mut Writer) {
    out.u32(p.id);
    out.u32(p.cell_a.0);
    out.u32(p.cell_b.0);
    for v in p.a_to_b_min_units {
        out.f32(v);
    }
    for v in p.a_to_b_max_units {
        out.f32(v);
    }
    for v in p.b_to_a_min_units {
        out.f32(v);
    }
    for v in p.b_to_a_max_units {
        out.f32(v);
    }
    out.f32(p.band_half_depth_units);
    out.u8(u8::from(p.open));
}

fn decode_portal_spec(r: &mut Reader<'_>) -> Result<PortalSpec, DecodeError> {
    let id = r.u32()?;
    let cell_a = CellId(r.u32()?);
    let cell_b = CellId(r.u32()?);
    let a_to_b_min_units = [r.f32()?, r.f32()?, r.f32()?];
    let a_to_b_max_units = [r.f32()?, r.f32()?, r.f32()?];
    let b_to_a_min_units = [r.f32()?, r.f32()?, r.f32()?];
    let b_to_a_max_units = [r.f32()?, r.f32()?, r.f32()?];
    let band_half_depth_units = r.f32()?;
    let open = r.u8()? != 0;
    Ok(PortalSpec {
        id,
        cell_a,
        cell_b,
        a_to_b_min_units,
        a_to_b_max_units,
        b_to_a_min_units,
        b_to_a_max_units,
        band_half_depth_units,
        open,
    })
}

fn encode_crossing(c: &CrossingEntry, out: &mut Writer) {
    out.u32(c.target_cell.0);
    out.u32(c.source_cell.0);
    out.u32(c.sim_id.0);
    out.u32(c.portal_id);
}

fn decode_crossing(r: &mut Reader<'_>) -> Result<CrossingEntry, DecodeError> {
    Ok(CrossingEntry {
        target_cell: CellId(r.u32()?),
        source_cell: CellId(r.u32()?),
        sim_id: SimId(r.u32()?),
        portal_id: r.u32()?,
    })
}
