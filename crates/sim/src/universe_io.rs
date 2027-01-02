//! Seam 5 standalone `CellParts`, optional multi-cell `UniverseHead` save format,
//! `M9`/`S13` save downgrade & split-party refusal, and multi-cell `.kjkr`
//! (`UniverseRecording`) with per-cell Step 3 received-result stream (`M10`).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use sim_core::tables::Tables;
use sim_core::universe::{
    CellFrame, CrossingEntry, Joint, ModuleTransition, Portal, PortalSpec, RigidXform, TimeRule,
    TransitionRule, UniverseMode,
};
use sim_core::{
    CampaignIdAllocator, CellId, CellIds, CellKind, DecodeError, DetQuat, SimId, SnapshotHash,
};

use sim_world::ModKvStore;
use sim_world::mod_data::{decode_tables, encode_tables};

use crate::cell_world::{CellSources, CellState, CellWorld};
use crate::handoff::{Arrival, Handoff, HandoffId};
use crate::input::{Seat, TickInput};
use crate::install::InstallError;
use crate::script::{CampaignScriptState, State as ScriptState};
use crate::snapshot::{Kind, Stash};
use crate::universe::Universe;
use crate::universe_modules::Leavers;
use crate::universe_newcomer::NewCharacter;
use crate::universe_space::{FIRST_OWN_CELL, SpaceLife};
use crate::universe_stash::{
    IncrementalStash, StashedCellEntry, decode_cell_frame, encode_cell_frame,
};
use crate::universe_waits::PortalWaits;
use crate::wire::{Reader, Versions, Writer};
use crate::world::scripts::Scripts;
use crate::world::{Level, StepReason, WorldConfig};

const CELL_PARTS_MAGIC: &[u8; 4] = b"KJKC";
pub const CELL_PARTS_FORMAT: u32 = 1;

const UNIVERSE_HEAD_MAGIC: &[u8; 4] = b"KJKU";
pub const UNIVERSE_HEAD_FORMAT: u32 = 1;

const UNIVERSE_REC_MAGIC: &[u8; 4] = b"KJRU";
pub const UNIVERSE_REC_FORMAT: u32 = 1;

/// Standalone per-cell checkpoint/save unit (`Seam 5` / `M4-13`).
///
/// Carries its own format version, BLAKE3 integrity digest, random streams and
/// counters ([`CellSources`], `S14`) and its [`CellState`], so any single cell
/// can be checkpointed, dropped, and restored independently.
#[derive(Clone, Debug)]
pub struct CellParts {
    pub cell_id: CellId,
    pub frame: CellFrame,
    pub sources: CellSources,
    pub snapshot_bytes: Vec<u8>,
    /// The scripts, and after them those who came from another cell, if anybody
    /// did (`CellState::encode`).
    pub cell_scripts_bytes: Vec<u8>,
    pub digest: [u8; 32],
    /// The formats that the snapshot and the scripts are in.
    versions: Versions,
}

impl CellParts {
    /// Captures a standalone [`CellParts`] checkpoint from a live [`CellWorld`].
    pub fn from_cell(cell: &mut CellWorld, frame: CellFrame) -> Self {
        Self::new(cell.cell_id(), frame, cell.sources(), &cell.state())
    }

    pub(crate) fn new(
        cell_id: CellId,
        frame: CellFrame,
        sources: CellSources,
        state: &CellState,
    ) -> Self {
        let [snapshot_bytes, cell_scripts_bytes] = state.encode();
        let digest = Self::compute_digest(
            cell_id,
            &frame,
            &sources,
            &snapshot_bytes,
            &cell_scripts_bytes,
        );
        Self {
            cell_id,
            frame,
            sources,
            snapshot_bytes,
            cell_scripts_bytes,
            digest,
            versions: Versions::WRITTEN,
        }
    }

    fn compute_digest(
        cell_id: CellId,
        frame: &CellFrame,
        sources: &CellSources,
        snapshot_bytes: &[u8],
        cell_scripts_bytes: &[u8],
    ) -> [u8; 32] {
        let mut w = Writer::default();
        w.u32(cell_id.0);
        encode_cell_frame(frame, &mut w);
        sources.encode(&mut w);
        w.section(snapshot_bytes);
        w.section(cell_scripts_bytes);
        *blake3::hash(&w.0).as_bytes()
    }

    /// Encodes this [`CellParts`] with magic header, version, and BLAKE3 digest.
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Writer::default();
        out.bytes(CELL_PARTS_MAGIC);
        out.u32(CELL_PARTS_FORMAT);
        self.versions.encode(&mut out);
        self.encode_body(&mut out);
        out.0
    }

    pub(crate) fn encode_body(&self, out: &mut Writer) {
        out.u32(self.cell_id.0);
        encode_cell_frame(&self.frame, out);
        self.sources.encode(out);
        out.bytes(&self.digest);
        out.section(&self.snapshot_bytes);
        out.section(&self.cell_scripts_bytes);
    }

    /// Decodes a standalone [`CellParts`] and verifies its BLAKE3 integrity digest.
    pub fn decode(bytes: &[u8]) -> Result<Self, DecodeError> {
        let mut r = Reader::new("CellParts", bytes);
        r.header(CELL_PARTS_MAGIC, CELL_PARTS_FORMAT)?;
        let versions = Versions::decode(&mut r)?;
        let parts = Self::decode_body(&mut r, versions)?;
        r.finish()?;
        Ok(parts)
    }

    fn decode_body(r: &mut Reader<'_>, versions: Versions) -> Result<Self, DecodeError> {
        let cell_id = CellId(r.u32()?);
        let frame = decode_cell_frame(r)?;
        let sources = CellSources::decode(r)?;
        let digest: [u8; 32] = r.take(32)?.try_into().expect("32 bytes");
        let snapshot_bytes = r.section()?.to_vec();
        let cell_scripts_bytes = r.section()?.to_vec();
        let expected = Self::compute_digest(
            cell_id,
            &frame,
            &sources,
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
            sources,
            snapshot_bytes,
            cell_scripts_bytes,
            digest,
            versions,
        })
    }

    /// Decodes the embedded [`CellState`].
    pub fn decode_state(&self) -> Result<CellState, DecodeError> {
        CellState::decode(
            [&self.snapshot_bytes, &self.cell_scripts_bytes],
            self.versions,
        )
    }

    /// Brings the cell back from `state`, what [`CellParts::decode_state`] read.
    fn restore(
        &self,
        state: CellState,
        campaign: CampaignScriptState,
        level: Level,
        rules: Arc<rules::RuleBook>,
    ) -> Result<CellWorld, InstallError> {
        CellWorld::restore(self.cell_id, state, &self.sources, campaign, level, rules)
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
    pub id_allocator: CampaignIdAllocator,
    /// Until which tick each entity that crossed a portal stays where it is.
    pub crossing_cooldown: BTreeMap<SimId, u64>,
    /// Whom a script's `StartNewModule` moves.
    pub transition_rule: TransitionRule,
    /// The modules that scripts sent players to, who have not left yet.
    pub transitions: Vec<ModuleTransition>,
    /// What the universe knows of the players of each of `transitions`.
    pub leavers: Vec<Leavers>,
    /// `Universe::moves_players`.
    pub moves_players: bool,
    pub frames: BTreeMap<CellId, CellFrame>,
    pub portals: Vec<Portal>,
    /// Whether portals wait for the players' clients, and what the clients have.
    /// A replay goes on with both. A loaded game keeps only the first, because
    /// its players' clients have loaded nothing yet.
    pub waits: PortalWaits,
    /// Whether the cells of open space meet and part by themselves, and what the
    /// universe remembers of them.
    pub space: SpaceLife,
    pub campaign_scripts_bytes: Vec<u8>,
    /// The modules that the party left before it had several cells. The
    /// snapshots of the cells do not repeat them.
    pub modules_left: Stash,
    /// The campaign tables of the mods. The snapshots of the cells do not repeat them.
    pub mod_tables: Tables,
    pub active_cells: BTreeMap<CellId, CellParts>,
    pub stashed: IncrementalStash,
    /// The formats that the scripts, the modules left and the active cells are
    /// in. Each stored cell has its own.
    pub(crate) versions: Versions,
}

impl UniverseHead {
    /// The campaign's half of the scripts.
    fn campaign_scripts(&self) -> Result<CampaignScriptState, DecodeError> {
        let bytes = &self.campaign_scripts_bytes;
        let mut r =
            Reader::new("UniverseHead.campaign_scripts", bytes).with_versions(self.versions);
        Ok(ScriptState::decode(&mut r)?.split_campaign_cell().0)
    }

    pub fn encode(&self) -> Vec<u8> {
        let mut out = Writer::default();
        out.bytes(UNIVERSE_HEAD_MAGIC);
        out.u32(UNIVERSE_HEAD_FORMAT);
        self.encode_body(&mut out);
        out.0
    }

    pub(crate) fn encode_body(&self, out: &mut Writer) {
        self.encode_main(out);
        encode_tables(&self.mod_tables, out);
        out.u32(self.active_cells.len() as u32);
        for parts in self.active_cells.values() {
            parts.encode_body(out);
        }
        self.stashed.encode(out);
    }

    /// Everything but the cells and the campaign tables of the mods.
    pub(crate) fn encode_main(&self, out: &mut Writer) {
        self.versions.encode(out);
        match self.mode {
            UniverseMode::SingleCell => {
                out.u8(0);
                out.u8(1);
            }
            UniverseMode::MultiCell { max_active_cells } => {
                out.u8(1);
                out.u16(max_active_cells);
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
        self.id_allocator.encode(out);
        out.u32(self.crossing_cooldown.len() as u32);
        for (id, until) in &self.crossing_cooldown {
            out.u32(id.0);
            out.u64(*until);
        }
        encode_transitions(
            (self.transition_rule, self.moves_players),
            &self.transitions,
            &self.leavers,
            out,
        );

        out.u32(self.frames.len() as u32);
        for frame in self.frames.values() {
            encode_cell_frame(frame, out);
        }

        out.u32(self.portals.len() as u32);
        for portal in &self.portals {
            encode_portal(portal, out);
        }
        self.waits.encode(out);
        self.space.encode(out);

        out.section(&self.campaign_scripts_bytes);
        out.section(self.modules_left.bytes());
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, DecodeError> {
        let mut r = Reader::new("UniverseHead", bytes);
        r.header(UNIVERSE_HEAD_MAGIC, UNIVERSE_HEAD_FORMAT)?;
        let head = Self::decode_body(&mut r)?;
        r.finish()?;
        Ok(head)
    }

    pub(crate) fn decode_body(r: &mut Reader<'_>) -> Result<Self, DecodeError> {
        let mut head = Self::decode_main(r)?;
        head.mod_tables = decode_tables(r)?;
        for _ in 0..r.u32()? {
            let at = r.at();
            let parts = CellParts::decode_body(r, head.versions)?;
            if head.active_cells.insert(parts.cell_id, parts).is_some() {
                return Err(r.invalid("active cell (it is there twice)", at));
            }
        }
        head.stashed = IncrementalStash::decode(r)?;
        head.checked(r)
    }

    /// The head, when its cells can be together in one universe.
    pub(crate) fn checked(self, r: &Reader<'_>) -> Result<Self, DecodeError> {
        let at = r.at();
        (self.mode.check_active(self.active_cells.len())).map_err(|broken| r.beyond(broken, at))?;
        let is_stored = |id: &CellId| self.stashed.contains_key(id);
        if self.active_cells.keys().any(is_stored) {
            return Err(r.invalid("active cell (it is there twice)", at));
        }
        let sources = self.active_cells.values().map(|parts| &parts.sources);
        let sources = sources.chain(self.stashed.iter().map(|(_, entry)| &entry.sources));
        let ids = sources.map(|sources| &sources.ids);
        if self.id_allocator.check_apart(ids).is_err() {
            return Err(r.invalid("run of ids (it overlaps another one)", at));
        }
        Ok(self)
    }

    /// Reads what [`Self::encode_main`] wrote. The head has no cells and no tables yet.
    pub(crate) fn decode_main(r: &mut Reader<'_>) -> Result<Self, DecodeError> {
        let versions = Versions::decode(r)?;
        let at = r.at();
        let mode = match r.u8()? {
            0 if r.u8()? == 1 => UniverseMode::SingleCell,
            1 => UniverseMode::MultiCell {
                max_active_cells: r.u16()?,
            },
            _ => return Err(r.invalid("UniverseMode", at)),
        };
        let mode = mode.checked().map_err(|broken| r.beyond(broken, at))?;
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
        let ids_at = r.at();
        let mut id_allocator = CampaignIdAllocator::decode(r)?;
        let mut crossing_cooldown = BTreeMap::new();
        for _ in 0..r.u32()? {
            crossing_cooldown.insert(SimId(r.u32()?), r.u64()?);
        }
        let Transitions {
            rule: transition_rule,
            moves_players,
            waiting: transitions,
            leavers,
        } = decode_transitions(r)?;

        let frame_count = r.u32()? as usize;
        let mut frames = BTreeMap::new();
        for _ in 0..frame_count {
            let at = r.at();
            let f = decode_cell_frame(r)?;
            if frames.insert(f.id, f).is_some() {
                return Err(r.invalid("frame (its cell has another one)", at));
            }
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
            let at = r.at();
            let mut portal = decode_portal(r)?;
            let placed = portal.ride(&frames);
            placed.ok_or_else(|| r.invalid("portal (it is too far away)", at))?;
            portals.push(portal);
        }
        let waits = PortalWaits::decode(r)?;
        let space = SpaceLife::decode(r)?;
        if !id_allocator.keep_to(space.handoffs.share) {
            return Err(r.invalid("ids (they are not in the share of the universe)", ids_at));
        }

        let campaign_scripts_bytes = r.section()?.to_vec();
        let modules_left = Stash::decode_stored(r.section()?, versions)?;
        Ok(Self {
            mode,
            universe_seed,
            primary_cell,
            tick,
            time_ms,
            paused_by,
            lost,
            id_allocator,
            crossing_cooldown,
            transition_rule,
            transitions,
            leavers,
            moves_players,
            frames,
            portals,
            waits,
            space,
            campaign_scripts_bytes,
            modules_left,
            mod_tables: Tables::default(),
            active_cells: BTreeMap::new(),
            stashed: IncrementalStash::default(),
            versions,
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
#[derive(Clone, Debug, PartialEq)]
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
    /// A stored cell is thrown away (`Universe::discard_stored_cell`).
    DiscardCell {
        cell: CellId,
    },
    /// The origin of a cell moved (`Universe::rebase_frame`).
    RebaseFrame {
        cell: CellId,
        steps: [i32; 3],
    },
    /// The host does not move the players of a cell to the module that a script
    /// there asked for (`Universe::refuse_module_transition`).
    RefuseModule {
        cell: CellId,
    },
    /// The host cannot load a module that players wait for (`Universe::refuse_module`).
    RefuseNamedModule {
        module: String,
    },
    /// A ship or a character left for another universe (`Universe::hand_off`).
    HandOff {
        lead: SimId,
        to: u16,
    },
    /// Something came from another universe (`Universe::take_in`). `handoff` is what
    /// `Handoff::encode` wrote.
    TakeIn {
        handoff: Arc<[u8]>,
        arrival: Box<Arrival>,
    },
    /// `Universe::turn_down`.
    TurnDown {
        handoff: HandoffId,
    },
    /// A script or a mod ended the journey of a ship (`Universe::interrupt_travel`).
    InterruptTravel {
        ship: SimId,
    },
    /// A player who is new got a character (`Universe::add_character`).
    AddCharacter {
        seat: Seat,
        new: Box<NewCharacter>,
    },
}

/// The universe at the beginning of a recording.
pub(crate) fn begin_again(
    head: &UniverseHead,
    rules: &Arc<rules::RuleBook>,
    level_for_cell: &mut dyn FnMut(CellId) -> Level,
) -> Result<Universe, String> {
    let (policy, rules) = (UniverseLoadPolicy::default(), Arc::clone(rules));
    let outcome = Universe::from_head_with_rules(head, level_for_cell, policy, rules);
    let mut universe = outcome.map_err(|e| e.to_string())?.universe;
    universe.waits = head.waits.clone();
    Ok(universe)
}

impl UniverseRecordedTick {
    /// Does the tick again. It is an error when the universe is not the same after it.
    pub(crate) fn repeat(
        &self,
        universe: &mut Universe,
        level_for_cell: &mut dyn FnMut(CellId) -> Level,
    ) -> Result<(), String> {
        for change in &self.lifecycle {
            carry_out(universe, change, level_for_cell)?;
        }
        let step = universe.step(self.tick, &self.input, self.msec, StepReason::Replay);
        let actual = step.universe_hash();
        match actual == self.universe_hash {
            true => Ok(()),
            false => Err(format!(
                "replay divergence at tick {}: expected {:?}, got {:?}",
                self.tick, self.universe_hash, actual
            )),
        }
    }
}

/// Does again to `universe` what happened to it between two ticks.
pub(crate) fn carry_out(
    universe: &mut Universe,
    change: &RecordedCellLifecycle,
    level_for_cell: &mut dyn FnMut(CellId) -> Level,
) -> Result<(), String> {
    match change {
        RecordedCellLifecycle::ActivateCell { cell, frame, .. } => {
            let level = level_for_cell(*cell);
            universe.activate_cell(*cell, *frame, level, WorldConfig::one_seat())
        }
        RecordedCellLifecycle::DemoteCell { cell, .. } => universe.demote_cell(*cell),
        RecordedCellLifecycle::DiscardCell { cell } => universe.discard_stored_cell(*cell),
        RecordedCellLifecycle::RebaseFrame { cell, steps } => universe.rebase_frame(*cell, *steps),
        RecordedCellLifecycle::RefuseModule { cell } => {
            match universe.refuse_module_transition(*cell) {
                true => Ok(()),
                false => Err(format!("no script of cell {} asks for a module", cell.0)),
            }
        }
        RecordedCellLifecycle::RefuseNamedModule { module } => {
            match universe.refuse_module(module) {
                true => Ok(()),
                false => Err(format!("nobody waits for the module {module}")),
            }
        }
        RecordedCellLifecycle::HandOff { lead, to } => (universe.hand_off(*lead, *to))
            .map(drop)
            .map_err(|refused| refused.to_string()),
        RecordedCellLifecycle::TakeIn { handoff, arrival } => {
            let handoff = Handoff::decode(handoff).map_err(|broken| broken.to_string())?;
            (universe.take_in(&handoff, arrival, level_for_cell))
                .map(drop)
                .map_err(|refused| refused.to_string())
        }
        RecordedCellLifecycle::TurnDown { handoff } => {
            universe.turn_down(*handoff);
            Ok(())
        }
        RecordedCellLifecycle::InterruptTravel { ship } => {
            universe.interrupt_travel(*ship);
            Ok(())
        }
        RecordedCellLifecycle::AddCharacter { seat, new } => {
            universe.add_character(*seat, new).map(drop)
        }
    }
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
    /// Whether a cell leased ids in this tick (`UniverseStep::leased`).
    pub leased: bool,
    pub universe_hash: SnapshotHash,
}

/// Complete multi-cell `.kjkr` recording (`UniverseHead` + per-tick inputs,
/// recorded lifecycle actions, Step 3 received-result deltas, and verification hashes).
#[derive(Clone, Debug)]
pub struct UniverseRecording {
    pub initial_head: UniverseHead,
    pub ticks: Vec<UniverseRecordedTick>,
    /// The rules of the universe. They are not in the file, so one that was read has the
    /// normal rules ([`Self::with_rules`]).
    pub rules: Arc<rules::RuleBook>,
}

impl UniverseRecording {
    pub fn start(universe: &mut Universe) -> Self {
        let rules = universe.rules();
        Self::from_head(universe.to_head()).with_rules(rules)
    }

    /// A recording that begins at `initial_head` and has no ticks yet. It has the normal rules.
    pub fn from_head(initial_head: UniverseHead) -> Self {
        Self {
            initial_head,
            ticks: Vec::new(),
            rules: Arc::new(rules::RuleBook::defaults()),
        }
    }

    /// The same recording for a replay with `rules`, such as those of a server with mods.
    #[must_use]
    pub fn with_rules(self, rules: Arc<rules::RuleBook>) -> Self {
        Self { rules, ..self }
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
        for &cid in step.snapshots.keys() {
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
                    cell_hash: step.cell_hash(cid).expect("cell snapshot present"),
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
            leased: step.leased,
            universe_hash: step.universe_hash(),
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
                    RecordedCellLifecycle::DiscardCell { cell } => {
                        out.u8(3);
                        out.u32(cell.0);
                    }
                    RecordedCellLifecycle::RebaseFrame { cell, steps } => {
                        out.u8(4);
                        out.u32(cell.0);
                        for steps in steps {
                            out.u32(*steps as u32);
                        }
                    }
                    RecordedCellLifecycle::RefuseModule { cell } => {
                        out.u8(5);
                        out.u32(cell.0);
                    }
                    RecordedCellLifecycle::RefuseNamedModule { module } => {
                        out.u8(11);
                        out.string(module);
                    }
                    RecordedCellLifecycle::HandOff { lead, to } => {
                        out.u8(6);
                        out.u32(lead.0);
                        out.u16(*to);
                    }
                    RecordedCellLifecycle::TakeIn { handoff, arrival } => {
                        out.u8(7);
                        out.section(handoff);
                        arrival.encode(&mut out);
                    }
                    RecordedCellLifecycle::TurnDown { handoff } => {
                        out.u8(8);
                        handoff.encode(&mut out);
                    }
                    RecordedCellLifecycle::InterruptTravel { ship } => {
                        out.u8(9);
                        out.u32(ship.0);
                    }
                    RecordedCellLifecycle::AddCharacter { seat, new } => {
                        out.u8(10);
                        out.u8(seat.0);
                        new.encode(&mut out);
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
            out.u8(u8::from(t.leased));
            out.bytes(&t.universe_hash.0);
        }
        out.0
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, DecodeError> {
        let mut r = Reader::new("UniverseRecording", bytes);
        r.header(UNIVERSE_REC_MAGIC, UNIVERSE_REC_FORMAT)?;
        let initial_head = UniverseHead::decode_body(&mut r)?;
        let mut r = r.with_versions(initial_head.versions);
        // A damaged file can name any count, so none of these is allocated for.
        let tick_count = r.u32()? as usize;
        let mut ticks = Vec::new();
        for _ in 0..tick_count {
            let tick = r.u64()?;
            let msec = r.u32()?;
            let input = TickInput::decode(&mut r)?;
            let lc_count = r.u32()? as usize;
            let mut lifecycle = Vec::new();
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
                    3 => lifecycle.push(RecordedCellLifecycle::DiscardCell {
                        cell: CellId(r.u32()?),
                    }),
                    4 => lifecycle.push(RecordedCellLifecycle::RebaseFrame {
                        cell: CellId(r.u32()?),
                        steps: [r.u32()? as i32, r.u32()? as i32, r.u32()? as i32],
                    }),
                    5 => lifecycle.push(RecordedCellLifecycle::RefuseModule {
                        cell: CellId(r.u32()?),
                    }),
                    11 => lifecycle.push(RecordedCellLifecycle::RefuseNamedModule {
                        module: r.string()?,
                    }),
                    6 => lifecycle.push(RecordedCellLifecycle::HandOff {
                        lead: SimId(r.u32()?),
                        to: r.u16()?,
                    }),
                    7 => lifecycle.push(RecordedCellLifecycle::TakeIn {
                        handoff: Arc::from(r.section()?),
                        arrival: Box::new(Arrival::decode(&mut r)?),
                    }),
                    8 => lifecycle.push(RecordedCellLifecycle::TurnDown {
                        handoff: HandoffId::decode(&mut r)?,
                    }),
                    9 => lifecycle.push(RecordedCellLifecycle::InterruptTravel {
                        ship: SimId(r.u32()?),
                    }),
                    10 => lifecycle.push(RecordedCellLifecycle::AddCharacter {
                        seat: Seat(r.u8()?),
                        new: Box::new(NewCharacter::decode(&mut r)?),
                    }),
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
                let mut inbound_crossings = Vec::new();
                for _ in 0..in_n {
                    inbound_crossings.push(decode_crossing(&mut r)?);
                }
                let out_n = r.u32()? as usize;
                let mut outbound_crossings = Vec::new();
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
            let leased = r.u8()? != 0;
            let universe_hash = SnapshotHash(r.take(32)?.try_into().expect("32 bytes"));
            ticks.push(UniverseRecordedTick {
                tick,
                msec,
                input,
                lifecycle,
                step3_deltas,
                leased,
                universe_hash,
            });
        }
        r.finish()?;
        Ok(Self {
            ticks,
            ..Self::from_head(initial_head)
        })
    }

    /// Replays every recorded tick (honoring the persisted `UniverseMode` &
    /// recorded `ActivateCell`/`DemoteCell` actions regardless of replay machine
    /// hardware tier — `S9`!) and verifies bit-identical `universe_hash` on every tick.
    pub fn replay<F>(&self, level_for_cell: F) -> Result<Universe, String>
    where
        F: FnMut(CellId) -> Level,
    {
        self.replay_each(level_for_cell, |_, _| {})
    }

    /// Does what `replay` does, and calls `after` after every tick with the
    /// universe and the number of the tick.
    pub fn replay_each<F>(
        &self,
        mut level_for_cell: F,
        mut after: impl FnMut(&mut Universe, u64),
    ) -> Result<Universe, String>
    where
        F: FnMut(CellId) -> Level,
    {
        let mut universe = begin_again(&self.initial_head, &self.rules, &mut level_for_cell)?;
        for rec in &self.ticks {
            rec.repeat(&mut universe, &mut level_for_cell)?;
            after(&mut universe, rec.tick);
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
        if self.initial_head.space.on && parts.frame.kind == CellKind::Space {
            return Err(format!(
                "{cell_id:?} cannot go on alone, because it meets other cells and parts from them"
            ));
        }
        let state = parts.decode_state().map_err(|e| e.to_string())?;
        let campaign = (self.initial_head.campaign_scripts()).map_err(|e| e.to_string())?;
        let mut cell = parts
            .restore(state, campaign, level, Arc::clone(&self.rules))
            .map_err(|e| e.to_string())?;
        // A universe tells its cells this in every tick.
        let world = &mut cell.sim_mut().world;
        world.resource_mut::<Scripts>().state.time_runs_on = parts.frame.time == TimeRule::Shared;
        (world.resource_mut::<ModKvStore>()).replace_tables(&self.initial_head.mod_tables);

        let mut verified = 0usize;
        for rec in &self.ticks {
            let Some(delta) = rec.step3_deltas.get(&cell_id) else {
                break;
            };
            if !delta.inbound_crossings.is_empty() || !delta.outbound_crossings.is_empty() {
                // Stop isolated crossing-free check at crossing boundaries (full replay verifies crossings).
                break;
            }
            // The universe leases the ids and moves the origins, so a cell alone
            // cannot go on past either.
            let moved = |lifecycle: &RecordedCellLifecycle| matches!(lifecycle, RecordedCellLifecycle::RebaseFrame { cell, .. } if *cell == cell_id);
            if rec.leased || rec.lifecycle.iter().any(moved) {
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
    /// What the cells changed since the last tick reaches all of them first.
    pub fn checkpoint_cell(&mut self, cell_id: CellId) -> Option<CellParts> {
        self.merge_cells();
        self.parts_of(cell_id)
    }

    fn parts_of(&mut self, cell_id: CellId) -> Option<CellParts> {
        let frame = self
            .frames()
            .get(&cell_id)
            .copied()
            .unwrap_or_else(|| CellFrame::root(cell_id));
        let cell = self.cell_mut(cell_id)?;
        Some(CellParts::from_cell(cell, frame))
    }

    /// Restores a standalone [`CellParts`] checkpoint directly into this universe (`M4-13`).
    /// The cell goes on with the counters it has here, because it may have given
    /// out ids since the checkpoint. A cell that this universe does not have
    /// leases new blocks, because the checkpoint's own may be in use. When the
    /// origin of the cell has moved since, the places of the checkpoint move too.
    pub fn restore_cell_checkpoint(
        &mut self,
        parts: &CellParts,
        level: Level,
    ) -> Result<(), String> {
        let state = parts.decode_state().map_err(|e| e.to_string())?;
        let mut cell = parts
            .restore(state, self.campaign().scripts.clone(), level, self.rules())
            .map_err(|e| e.to_string())?;
        let way = (self.frames().get(&parts.cell_id))
            .map(|frame| frame.since(parts.frame.moved_steps))
            .filter(|way| *way != RigidXform::IDENTITY);
        if let Some(way) = way {
            cell.sim_mut().rebase(way, self.campaign())?;
        }
        let ids = self.cell_ids(parts.cell_id).unwrap_or(CellIds::EMPTY);
        cell.sim_mut().set_cell_ids(ids);
        self.insert_restored_cell(parts.cell_id, parts.frame, cell);
        self.refill_leases();
        Ok(())
    }

    /// Builds a [`UniverseHead`] snapshot of the full universe (`Seam 5`). What
    /// the cells changed since the last tick reaches the campaign first.
    pub fn to_head(&mut self) -> UniverseHead {
        self.checkpoint().finish()
    }

    /// The head without its active cells and without the scripts of the campaign.
    pub(crate) fn bare_head(&self) -> UniverseHead {
        UniverseHead {
            mode: self.mode(),
            universe_seed: self.universe_seed(),
            primary_cell: self.primary_cell(),
            tick: self.campaign().clock.tick,
            time_ms: self.campaign().clock.time_ms,
            paused_by: self.campaign().paused_by,
            lost: self.campaign().lost,
            id_allocator: self.id_allocator().clone(),
            crossing_cooldown: self.crossing_cooldown().clone(),
            transition_rule: self.transition_rule(),
            transitions: self.module_transitions().to_vec(),
            leavers: self.leavers.clone(),
            moves_players: self.moves_players(),
            frames: self.frames().clone(),
            portals: self.portals().to_vec(),
            waits: self.waits.clone(),
            space: self.space.clone(),
            campaign_scripts_bytes: Vec::new(),
            modules_left: self.modules_left(),
            mod_tables: self.campaign().mod_kv.data().tables.clone(),
            active_cells: BTreeMap::new(),
            stashed: self.incremental_stash().clone(),
            versions: Versions::WRITTEN,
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
        level_for_cell: F,
        policy: UniverseLoadPolicy,
    ) -> Result<UniverseLoadOutcome, UniverseLoadError>
    where
        F: FnMut(CellId) -> Level,
    {
        let rules = Arc::new(rules::RuleBook::defaults());
        Self::from_head_with_rules(head, level_for_cell, policy, rules)
    }

    /// [`Universe::from_head`] under a loaded [`rules::RuleBook`].
    pub fn from_head_with_rules<F>(
        head: &UniverseHead,
        mut level_for_cell: F,
        policy: UniverseLoadPolicy,
        rules: Arc<rules::RuleBook>,
    ) -> Result<UniverseLoadOutcome, UniverseLoadError>
    where
        F: FnMut(CellId) -> Level,
    {
        // The host does not know the cells that the universe made by itself. All of them are
        // open space or the room inside of a ship. The inside of a ship that came from another
        // universe of the server can have a number like theirs and keep its own level.
        let mut level_for_cell = |cell: CellId| {
            let level = level_for_cell(head.space.like(cell));
            let ship = head.space.rooms.get(&cell);
            if let Some(room) = ship.and_then(|ship| level.inside_of(*ship)) {
                return room;
            }
            let is_inside =
                (head.frames.get(&cell)).is_some_and(|frame| frame.kind == CellKind::Interior);
            match cell.0 >= FIRST_OWN_CELL && !is_inside {
                true => level.as_open_space(),
                false => level,
            }
        };
        // Decode all active cells first to inspect live seat placement for `M9`/`S13`.
        let mut decoded_cells: BTreeMap<CellId, (CellState, &CellParts)> = BTreeMap::new();
        let mut seat_cells: BTreeMap<Seat, CellId> = BTreeMap::new();
        for (&cid, parts) in &head.active_cells {
            let state = parts.decode_state().map_err(UniverseLoadError::Decode)?;
            for ent in &state.snapshot.entities {
                if let Kind::Avatar(seat) = ent.kind {
                    seat_cells.insert(seat, cid);
                }
            }
            decoded_cells.insert(cid, (state, parts));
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
        let camp_scripts = head.campaign_scripts().map_err(UniverseLoadError::Decode)?;
        let mut restore = |parts: &CellParts, state: CellState| {
            let level = level_for_cell(parts.cell_id);
            (parts.restore(state, camp_scripts.clone(), level, Arc::clone(&rules)))
                .map_err(|e| UniverseLoadError::Install(e.to_string()))
        };

        // Build primary cell first.
        let (primary_state, primary_parts) =
            decoded_cells.remove(&head.primary_cell).ok_or_else(|| {
                UniverseLoadError::Install(format!(
                    "primary cell {:?} missing from UniverseHead",
                    head.primary_cell
                ))
            })?;
        let primary_cell = restore(primary_parts, primary_state)?;

        let mut universe = Universe::from_single_cell(primary_cell, head.universe_seed);
        universe.resume(head, camp_scripts.clone());
        universe.fill_frame(head.primary_cell);
        if needs_downgrade {
            (universe.set_mode(UniverseMode::SingleCell))
                .map_err(|e| UniverseLoadError::Install(e.to_string()))?;
        }

        // Restore remaining active cells, or collapse/gather them on `M9`/`S13` downgrade!
        let mut downgraded_notice = None;
        if needs_downgrade {
            // Temporarily mount non-primary cells only if gathering split seats into primary.
            for (cid, (state, parts)) in decoded_cells {
                let snap = &state.snapshot;
                let has_seats = snap
                    .entities
                    .iter()
                    .any(|e| matches!(e.kind, Kind::Avatar(_)));
                if has_seats && policy.allow_gather_downgrade {
                    let seat_ids: Vec<SimId> = snap
                        .entities
                        .iter()
                        .filter(|e| matches!(e.kind, Kind::Avatar(_)))
                        .map(|e| e.id)
                        .collect();
                    let tmp = restore(parts, state)?;
                    universe.insert_restored_cell(cid, parts.frame, tmp);
                    for sid in seat_ids {
                        let _ = universe.rehome_entity(sid, cid, head.primary_cell);
                    }
                    let _ = universe.demote_cell(cid);
                } else {
                    let entry = StashedCellEntry::compress(
                        cid,
                        parts.frame,
                        String::new(),
                        &state,
                        parts.sources,
                    )
                    .map_err(|e| UniverseLoadError::Install(e.to_string()))?;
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
            for (cid, (state, parts)) in decoded_cells {
                let cell = restore(parts, state)?;
                universe.insert_restored_cell(cid, parts.frame, cell);
            }
            if universe.mode().is_multi_cell() {
                universe.publish();
            }
        }

        universe.rebuild_entity_index();
        Ok(UniverseLoadOutcome {
            universe,
            downgraded_notice,
        })
    }
}

/// This bit of the byte with the transition rule says that the universe moves its players
/// itself (`Universe::moves_players`).
const MOVES_PLAYERS: u8 = 0x80;
/// The bits of the byte in front of a transition. It is of one cell, it is of a group in there,
/// and its module runs already.
const ONE_CELL: u8 = 1;
const ONE_GROUP: u8 = 2;
const IS_OPEN: u8 = 4;

/// Whom `StartNewModule` moves, and the modules that players wait for.
pub(crate) fn encode_transitions(
    (rule, moves_players): (TransitionRule, bool),
    waiting: &[ModuleTransition],
    leavers: &[Leavers],
    out: &mut Writer,
) {
    let moves = if moves_players { MOVES_PLAYERS } else { 0 };
    out.u8(rule as u8 | moves);
    out.u32(waiting.len() as u32);
    for (transition, own) in waiting.iter().zip(leavers) {
        let bit = |is_set: bool, bit: u8| if is_set { bit } else { 0 };
        out.u8(bit(transition.cell.is_some(), ONE_CELL)
            | bit(own.seats.is_some(), ONE_GROUP)
            | bit(own.open_ms.is_some(), IS_OPEN));
        out.u32(transition.cell.unwrap_or(CellId::ROOT).0);
        out.string(&transition.module);
        out.string(&transition.waypoint);
        if let Some(seats) = &own.seats {
            out.u8(seats.len() as u8);
            for seat in seats {
                out.u8(seat.0);
            }
        }
        if let Some(open_ms) = own.open_ms {
            out.u64(open_ms);
        }
    }
}

/// What [`encode_transitions`] wrote.
struct Transitions {
    rule: TransitionRule,
    moves_players: bool,
    waiting: Vec<ModuleTransition>,
    leavers: Vec<Leavers>,
}

fn decode_transitions(r: &mut Reader<'_>) -> Result<Transitions, DecodeError> {
    let at = r.at();
    let first = r.u8()?;
    let rule = TransitionRule::from_u8(first & !MOVES_PLAYERS);
    let mut read = Transitions {
        rule: rule.ok_or(r.invalid("transition rule", at))?,
        moves_players: first & MOVES_PLAYERS != 0,
        waiting: Vec::new(),
        leavers: Vec::new(),
    };
    for _ in 0..r.u32()? {
        let has = r.u8()?;
        let cell = CellId(r.u32()?);
        read.waiting.push(ModuleTransition {
            cell: (has & ONE_CELL != 0).then_some(cell),
            module: r.string()?,
            waypoint: r.string()?,
        });
        let mut own = Leavers::default();
        if has & ONE_GROUP != 0 {
            let mut seats = BTreeSet::new();
            for _ in 0..r.u8()? {
                seats.insert(Seat(r.u8()?));
            }
            own.seats = Some(seats);
        }
        if has & IS_OPEN != 0 {
            own.open_ms = Some(r.u64()?);
        }
        read.leavers.push(own);
    }
    Ok(read)
}

/// Where the boxes of `portal` are now is left out, because it follows from the
/// frames (`Portal::placed`).
pub(crate) fn encode_portal(portal: &Portal, out: &mut Writer) {
    encode_portal_spec(&portal.spec, out);
    // The lowest bit says whether the portal is open, and the others have the joint.
    out.u8(u8::from(portal.spec.open) | (portal.joint as u8) << 1);
    for rest in portal.rest {
        for mm in rest.delta_mm {
            out.u64(mm as u64);
        }
        for um in rest.delta_um {
            out.u16(um);
        }
        rest.from.encode(out);
        rest.to.encode(out);
    }
}

/// A portal at rest. The caller puts it into its frames.
fn decode_portal(r: &mut Reader<'_>) -> Result<Portal, DecodeError> {
    let at = r.at();
    let mut portal = Portal::new(decode_portal_spec(r)?);
    let state = r.u8()?;
    portal.spec.open = state & 1 != 0;
    portal.joint = Joint::from_u8(state >> 1).ok_or_else(|| r.invalid("joint of a portal", at))?;
    for rest in &mut portal.rest {
        for mm in &mut rest.delta_mm {
            *mm = r.u64()? as i64;
        }
        for um in &mut rest.delta_um {
            *um = r.u16()?;
        }
        rest.from = DetQuat::decode(r)?;
        rest.to = DetQuat::decode(r)?;
    }
    portal.checked().map_err(|broken| r.beyond(broken, at))
}

/// The numbers of a portal. Whether it is open comes behind them.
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
    Ok(PortalSpec {
        id,
        cell_a,
        cell_b,
        a_to_b_min_units,
        a_to_b_max_units,
        b_to_a_min_units,
        b_to_a_max_units,
        band_half_depth_units,
        open: false,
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

// ---------------------------------------------------------------------------
// Frames and portals in co-op messages. They have the bytes of a save.

/// `frame` as a save stores it.
pub fn cell_frame_bytes(frame: &CellFrame) -> Vec<u8> {
    let mut out = Writer::default();
    encode_cell_frame(frame, &mut out);
    out.0
}

/// Reads what `cell_frame_bytes` wrote.
pub fn read_cell_frame(bytes: &[u8]) -> Result<CellFrame, DecodeError> {
    let mut input = Reader::new("CellFrame", bytes);
    let frame = decode_cell_frame(&mut input)?;
    input.finish()?;
    Ok(frame)
}

/// `portals` as a save stores them, one after the other.
pub fn portals_bytes(portals: &[Portal]) -> Vec<u8> {
    let mut out = Writer::default();
    for portal in portals {
        encode_portal(portal, &mut out);
    }
    out.0
}

/// Reads `count` portals from the start of `bytes`. Returns them and the
/// number of bytes they took.
pub fn read_portals(bytes: &[u8], count: usize) -> Result<(Vec<Portal>, usize), DecodeError> {
    let mut input = Reader::new("Portal", bytes);
    let portals = (0..count)
        .map(|_| decode_portal(&mut input))
        .collect::<Result<_, _>>()?;
    Ok((portals, input.at()))
}
