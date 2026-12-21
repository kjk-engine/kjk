//! Multi-cell `Universe` coordinator (`PR 4.1a` + `PR 4.1b` foundations).
//!
//! Coordinates 1 to `MAX_ACTIVE_CELLS_M4` (3) simultaneously active [`CellWorld`]s
//! around a single authoritative [`CampaignState`], exact Seam 2 [`CellFrame`]s,
//! deterministic block ID leasing (`CampaignIdAllocator`), Step 1 universe clock /
//! pause / world-freeze / defeat authority, persisted per-cell RNG streams, and
//! deterministic Step 4 entity crossings sorted by `(target_cell, source_cell, sim_id)`.
//!
//! In `UniverseMode::SingleCell` (default), `Universe::step` bypasses all multi-cell
//! overhead and delegates directly to the active cell.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use collision::UNIT;
use sim_core::hooks::ComponentSync;
use sim_core::universe::{
    CampaignIdAllocator, CellFrame, CrossingEntry, LeaseCounterKind, PortalSpec, RigidXform,
    UniverseMode, derive_cell_rng_streams, frame_xform,
};
use sim_core::{CellId, SimId, SimRng, SnapshotHash};
use sim_world::history::History;
use sim_world::party::PartyState;
use sim_world::universe_views::{
    ActiveEntityEntry, CampaignIntent, CampaignOverlay, PortalNeighbor, PortalNeighborView,
    SeamEntityPose, UniversePartyView,
};
use sim_world::{Avatar, Bolt, Clock, CombatLevel, Fighting, Id, NextId, Placed, Player, Streams};

use crate::action::{Action, ActionRoute};
use crate::campaign::CampaignState;
use crate::cell_world::CellWorld;
use crate::components::ModComponentTables;
use crate::input::{Seat, TickInput};
use crate::install::InstallError;
use crate::script::CellScriptState;
use crate::snapshot::{EntityState, Kind, Snapshot};
use crate::world::falls::Lost;
use crate::world::scripts::Scripts;
use crate::world::{Level, StepReason, WorldConfig};

/// Persisted snapshot + RNG state of a demoted cell (`M8` / `S14`).
#[derive(Clone)]
pub struct StashedCell {
    pub cell_id: CellId,
    pub frame: CellFrame,
    pub snapshot: Snapshot,
    pub cell_scripts: CellScriptState,
    pub shared_rng: SimRng,
    pub authority_rng: SimRng,
}

/// Output of one [`Universe::step`] tick across all active cells.
#[derive(Clone)]
pub struct UniverseStep {
    pub tick: u64,
    pub time_ms: u64,
    pub primary_cell: CellId,
    pub snapshots: BTreeMap<CellId, Snapshot>,
    pub crossings: Vec<CrossingEntry>,
    pub universe_hash: SnapshotHash,
}

/// Multi-cell simulation coordinator (`PR 4.1a`).
pub struct Universe {
    mode: UniverseMode,
    universe_seed: u64,
    campaign: CampaignState,
    id_allocator: CampaignIdAllocator,
    frames: BTreeMap<CellId, CellFrame>,
    portals: Vec<PortalSpec>,
    cells: BTreeMap<CellId, CellWorld>,
    stashed_cells: BTreeMap<CellId, StashedCell>,
    seat_cells: BTreeMap<Seat, CellId>,
    primary_cell: CellId,
    last_crossings: Vec<CrossingEntry>,
    /// Tracks which cell currently holds each entity ID (updated every Step 1 & Step 4).
    entity_cells: BTreeMap<SimId, CellId>,
}

impl Universe {
    /// Creates a new single-cell [`Universe`] wrapping a fresh [`SimWorld`].
    pub fn new_single_cell(config: WorldConfig, level: Level) -> Result<Self, InstallError> {
        let cell = CellWorld::new(CellId::ROOT, config, level)?;
        Ok(Self::from_single_cell(cell, config.seed))
    }

    /// Wraps an existing [`CellWorld`] as a `UniverseMode::SingleCell` universe.
    pub fn from_single_cell(cell: CellWorld, universe_seed: u64) -> Self {
        let cell_id = cell.cell_id();
        let campaign = cell.extract_campaign();
        let id_allocator = CampaignIdAllocator::new(
            campaign.next_id,
            campaign.scripts.next_item,
            campaign.scripts.next_effect,
            campaign.scripts.next,
        );
        let mut frames = BTreeMap::new();
        frames.insert(cell_id, CellFrame::root(cell_id));
        let mut cells = BTreeMap::new();
        cells.insert(cell_id, cell);
        let mut universe = Self {
            mode: UniverseMode::SingleCell,
            universe_seed,
            campaign,
            id_allocator,
            frames,
            portals: Vec::new(),
            cells,
            stashed_cells: BTreeMap::new(),
            seat_cells: BTreeMap::new(),
            primary_cell: cell_id,
            last_crossings: Vec::new(),
            entity_cells: BTreeMap::new(),
        };
        universe.rebuild_entity_index();
        universe
    }

    /// Creates a multi-cell [`Universe`] with `max_active_cells` (`1..=3`),
    /// initial root cell `root_id`, and frame `root_frame`.
    pub fn new_multi_cell(
        max_active_cells: u8,
        root_id: CellId,
        root_frame: CellFrame,
        config: WorldConfig,
        level: Level,
    ) -> Result<Self, InstallError> {
        let mut cell = CellWorld::new(root_id, config, level)?;
        let (shared, authority) = derive_cell_rng_streams(config.seed, root_id);
        {
            let mut streams = cell.sim_mut().world.resource_mut::<Streams>();
            streams.shared = shared;
            streams.authority = authority;
        }
        let mut u = Self::from_single_cell(cell, config.seed);
        u.mode = UniverseMode::multi_cell(max_active_cells);
        u.frames.insert(root_id, root_frame);
        // Lease the initial ID block for the root cell (`B3`).
        u.lease_initial_blocks_for_cell(root_id);
        Ok(u)
    }

    pub fn mode(&self) -> UniverseMode {
        self.mode
    }

    pub fn set_mode(&mut self, mode: UniverseMode) {
        self.mode = mode;
    }

    pub fn primary_cell(&self) -> CellId {
        self.primary_cell
    }

    pub fn set_primary_cell(&mut self, cell_id: CellId) -> bool {
        if self.cells.contains_key(&cell_id) {
            self.primary_cell = cell_id;
            true
        } else {
            false
        }
    }

    pub fn campaign(&self) -> &CampaignState {
        &self.campaign
    }

    pub fn campaign_mut(&mut self) -> &mut CampaignState {
        &mut self.campaign
    }

    pub fn id_allocator(&self) -> &CampaignIdAllocator {
        &self.id_allocator
    }

    pub fn frames(&self) -> &BTreeMap<CellId, CellFrame> {
        &self.frames
    }

    pub fn portals(&self) -> &[PortalSpec] {
        &self.portals
    }

    pub fn add_portal(&mut self, portal: PortalSpec) {
        self.portals.push(portal);
    }

    pub fn cell(&self, id: CellId) -> Option<&CellWorld> {
        self.cells.get(&id)
    }

    pub fn cell_mut(&mut self, id: CellId) -> Option<&mut CellWorld> {
        self.cells.get_mut(&id)
    }

    pub fn active_cell_ids(&self) -> Vec<CellId> {
        self.cells.keys().copied().collect()
    }

    pub fn stashed_cells(&self) -> &BTreeMap<CellId, StashedCell> {
        &self.stashed_cells
    }

    pub fn seat_cell(&self, seat: Seat) -> Option<CellId> {
        self.seat_cells.get(&seat).copied()
    }

    pub fn entity_cell(&self, id: SimId) -> Option<CellId> {
        self.entity_cells.get(&id).copied()
    }

    pub fn last_crossings(&self) -> &[CrossingEntry] {
        &self.last_crossings
    }

    /// Returns `(shared, authority)` RNG stream states for an active cell (`M8`/`S14`).
    pub fn cell_streams(&self, id: CellId) -> Option<(SimRng, SimRng)> {
        let cell = self.cells.get(&id)?;
        let streams = cell.sim().world.resource::<Streams>();
        Some((streams.shared, streams.authority))
    }

    /// Spawns a `Bolt(Missile)` inside an active cell using its leased `NextId` counter.
    pub fn spawn_bolt_in_cell(
        &mut self,
        cell_id: CellId,
        missile: sim_world::Missile,
    ) -> Option<SimId> {
        let cell = self.cells.get_mut(&cell_id)?;
        let world = &mut cell.sim_mut().world;
        let next = world.resource::<NextId>().0;
        world.resource_mut::<NextId>().0 = next.saturating_add(1);
        let sim_id = SimId(next);
        world.spawn((Id(sim_id), Bolt(missile)));
        self.entity_cells.insert(sim_id, cell_id);
        Some(sim_id)
    }

    /// Leases deterministic ID blocks for all 4 shared counters (`B3`) and applies
    /// them to `cell_id`.
    fn lease_initial_blocks_for_cell(&mut self, cell_id: CellId) {
        let Ok(ent_blk) = self.id_allocator.lease(cell_id, LeaseCounterKind::EntityId) else {
            return;
        };
        let Ok(item_blk) = self.id_allocator.lease(cell_id, LeaseCounterKind::ItemId) else {
            return;
        };
        let Ok(eff_blk) = self.id_allocator.lease(cell_id, LeaseCounterKind::EffectId) else {
            return;
        };
        let Ok(ord_blk) = self
            .id_allocator
            .lease(cell_id, LeaseCounterKind::DeferredOrder)
        else {
            return;
        };
        if let Some(cell) = self.cells.get_mut(&cell_id) {
            let world = &mut cell.sim_mut().world;
            let cur_next = world.resource::<NextId>().0;
            world.resource_mut::<NextId>().0 = cur_next.max(ent_blk.start as u32);
            let mut scripts = world.resource_mut::<Scripts>();
            scripts.state.next_item = scripts.state.next_item.max(item_blk.start as u32);
            scripts.state.next_effect = scripts.state.next_effect.max(eff_blk.start as u32);
            scripts.state.next = scripts.state.next.max(ord_blk.start);
        }
        self.campaign.next_id = self.id_allocator.highest_leased_entity_id();
    }

    /// Activates a cell in `MultiCell` mode (Step 5 / host lifecycle).
    ///
    /// If `cell_id` was previously demoted into `stashed_cells`, restores its
    /// persisted snapshot, `CellScriptState`, and **persisted `Streams`** (`M8` / `S14`)
    /// so re-entering never replays identical RNG rolls! Otherwise initializes fresh
    /// deterministic `Streams` via `derive_cell_rng_streams(universe_seed, cell_id)`.
    pub fn activate_cell(
        &mut self,
        cell_id: CellId,
        frame: CellFrame,
        level: Level,
        config: WorldConfig,
    ) -> Result<(), String> {
        if self.cells.contains_key(&cell_id) {
            return Ok(());
        }
        let max = usize::from(self.mode.max_active_cells());
        if self.cells.len() >= max {
            return Err(format!(
                "cannot activate cell {:?}: already at max_active_cells={max}",
                cell_id
            ));
        }

        let mut cell = if let Some(stashed) = self.stashed_cells.remove(&cell_id) {
            let mut restored = CellWorld::from_snapshot(cell_id, &stashed.snapshot, level)
                .map_err(|e| e.to_string())?;
            {
                let world = &mut restored.sim_mut().world;
                let mut streams = world.resource_mut::<Streams>();
                streams.shared = stashed.shared_rng;
                streams.authority = stashed.authority_rng;
                let mut scripts = world.resource_mut::<Scripts>();
                scripts.state = crate::script::State::join_campaign_cell(
                    self.campaign.scripts.clone(),
                    stashed.cell_scripts,
                );
            }
            restored
        } else {
            // Spawn fresh cell without duplicating seats already living in other cells!
            let mut empty_cfg = config;
            empty_cfg.seats = 0;
            let mut fresh = CellWorld::new(cell_id, empty_cfg, level).map_err(|e| e.to_string())?;
            let (shared, authority) = derive_cell_rng_streams(self.universe_seed, cell_id);
            {
                let mut streams = fresh.sim_mut().world.resource_mut::<Streams>();
                streams.shared = shared;
                streams.authority = authority;
            }
            fresh
        };

        cell.apply_campaign(&self.campaign);
        self.frames.insert(cell_id, frame);
        self.cells.insert(cell_id, cell);
        self.lease_initial_blocks_for_cell(cell_id);
        self.rebuild_entity_index();
        Ok(())
    }

    /// Demotes an active cell into `stashed_cells`, preserving its exact `Streams`
    /// (`M8` / `S14`) and `CellScriptState` while refusing to demote a cell that
    /// currently holds a connected seat avatar.
    pub fn demote_cell(&mut self, cell_id: CellId) -> Result<(), String> {
        if self.cells.len() <= 1 {
            return Err("cannot demote the last active cell".into());
        }
        if self.seat_cells.values().any(|&c| c == cell_id) {
            return Err(format!(
                "cannot demote cell {:?}: occupied by a live seat",
                cell_id
            ));
        }
        let mut cell = self
            .cells
            .remove(&cell_id)
            .ok_or_else(|| format!("cell {:?} is not active", cell_id))?;
        let snapshot = cell.snapshot();
        let (_, cell_scripts) = cell.split_script_state();
        let streams = cell.sim().world.resource::<Streams>();
        let (shared_rng, authority_rng) = (streams.shared, streams.authority);
        let frame = self
            .frames
            .get(&cell_id)
            .copied()
            .unwrap_or_else(|| CellFrame::root(cell_id));
        self.stashed_cells.insert(
            cell_id,
            StashedCell {
                cell_id,
                frame,
                snapshot,
                cell_scripts,
                shared_rng,
                authority_rng,
            },
        );
        if self.primary_cell == cell_id {
            if let Some(&first) = self.cells.keys().next() {
                self.primary_cell = first;
            }
        }
        self.rebuild_entity_index();
        Ok(())
    }

    /// Rebases `cell_id`'s frame origin by `delta_units_256` and bumps `rebase_count`.
    pub fn rebase_frame(&mut self, cell_id: CellId, delta_units_256: [i64; 3]) -> bool {
        let Some(frame) = self.frames.get_mut(&cell_id) else {
            return false;
        };
        for axis in 0..3 {
            frame.origin_units_256[axis] =
                frame.origin_units_256[axis].saturating_add(delta_units_256[axis]);
        }
        frame.rebase_count = frame.rebase_count.wrapping_add(1);
        true
    }

    /// Rebuilds the canonical `entity_cells` and `seat_cells` index across all active cells.
    pub fn rebuild_entity_index(&mut self) {
        self.entity_cells.clear();
        self.seat_cells.clear();
        for (&cell_id, cell) in &mut self.cells {
            let world = &mut cell.sim_mut().world;
            let mut q = world.query::<(&Id, Option<&Avatar>)>();
            for (id, avatar) in q.iter(world) {
                self.entity_cells.insert(id.0, cell_id);
                if let Some(seat) = avatar {
                    self.seat_cells.insert(seat.0, cell_id);
                }
            }
        }
    }

    /// Executes one full deterministic universe tick (Steps 1–5).
    ///
    /// In `UniverseMode::SingleCell`, bypasses all multi-cell machinery and steps
    /// the single active cell directly.
    pub fn step(
        &mut self,
        tick: u64,
        input: &TickInput,
        msec: u32,
        reason: StepReason,
    ) -> UniverseStep {
        self.last_crossings.clear();

        if !self.mode.is_multi_cell() && self.cells.len() == 1 {
            let cell_id = self.primary_cell;
            let snap = self
                .cells
                .get_mut(&cell_id)
                .expect("primary cell present")
                .step(tick, input, msec, reason);
            self.campaign = self.cells[&cell_id].extract_campaign();
            self.rebuild_entity_index();
            let hash = snap.hash();
            let mut snapshots = BTreeMap::new();
            snapshots.insert(cell_id, snap);
            return UniverseStep {
                tick,
                time_ms: self.campaign.clock.time_ms,
                primary_cell: cell_id,
                snapshots,
                crossings: Vec::new(),
                universe_hash: hash,
            };
        }

        // =====================================================================
        // STEP 1: Universe Authority — Clock, Pause, Defeat, Routing, Read Views
        // =====================================================================
        self.rebuild_entity_index();

        // Handle universe-level Break / Resume / Solo actions ONCE (`B1` / `S12`).
        let mut cell_inputs: BTreeMap<CellId, TickInput> = self
            .cells
            .keys()
            .map(|&cid| (cid, TickInput::default()))
            .collect();

        for (seat, cmd) in input.iter() {
            let seat_cell = self
                .seat_cells
                .get(&seat)
                .copied()
                .unwrap_or(self.primary_cell);
            if let Some(ci) = cell_inputs.get_mut(&seat_cell) {
                ci.insert(seat, *cmd);
            }
        }
        for (seat, lag) in input.views() {
            let seat_cell = self
                .seat_cells
                .get(&seat)
                .copied()
                .unwrap_or(self.primary_cell);
            if let Some(ci) = cell_inputs.get_mut(&seat_cell) {
                ci.set_view_lag(seat, lag);
            }
        }

        let mut universe_actions: Vec<(Seat, Action)> = Vec::new();
        for (seat, act) in input.actions() {
            let seat_cell = self
                .seat_cells
                .get(seat)
                .copied()
                .unwrap_or(self.primary_cell);
            match act.route(seat_cell, &|id| self.entity_cells.get(&id).copied()) {
                ActionRoute::Universe => universe_actions.push((*seat, act.clone())),
                ActionRoute::TargetCell(target_cell) => {
                    let unwrapped = match act {
                        Action::InCell { action, .. } => action.as_ref().clone(),
                        other => other.clone(),
                    };
                    if let Some(ci) = cell_inputs.get_mut(&target_cell) {
                        ci.act(*seat, unwrapped);
                    }
                }
                ActionRoute::SeatCell => {
                    if let Some(ci) = cell_inputs.get_mut(&seat_cell) {
                        ci.act(*seat, act.clone());
                    }
                }
            }
        }

        // Evaluate Step 1 universe pause decision ONCE (`B1` / `S12`).
        for (seat, act) in &universe_actions {
            match act {
                Action::Break => {
                    if self.campaign.paused_by.is_none() {
                        self.campaign.paused_by = Some(*seat);
                    }
                }
                Action::Resume => {
                    self.campaign.paused_by = None;
                }
                Action::Solo(on) => {
                    self.campaign.scripts.party.solo = *on;
                }
                _ => {
                    // Forward remaining universe actions to primary cell's Step 2.
                    if let Some(ci) = cell_inputs.get_mut(&self.primary_cell) {
                        ci.act(*seat, act.clone());
                    }
                }
            }
        }

        // Evaluate universe-wide defeat (`H5` / `S11`) and build frozen `UniversePartyView`.
        let mut party_view = UniversePartyView::default();
        party_view.seat_cells = self.seat_cells.clone();
        let mut total_party_bodies = 0usize;
        let mut standing_party_bodies = 0usize;

        for (&cell_id, cell) in &mut self.cells {
            let to_root =
                frame_xform(&self.frames, cell_id, CellId::ROOT).unwrap_or(RigidXform::IDENTITY);
            let world = &mut cell.sim_mut().world;
            if world.resource::<sim_world::mod_state::InCombat>().0 {
                party_view.any_in_combat = true;
            }
            if !world
                .resource::<sim_world::ConversationHold>()
                .speakers
                .is_empty()
            {
                party_view.world_frozen = true;
            }
            let mut q = world.query::<(
                &Id,
                Option<&Avatar>,
                Option<&Player>,
                Option<&Placed>,
                Option<&Fighting>,
            )>();
            for (id, avatar, player, placed, fighting) in q.iter(world) {
                let local_units = if let Some(p) = player {
                    p.0.origin
                } else if let Some(pl) = placed {
                    [pl.0[0] / UNIT, pl.0[1] / UNIT, pl.0[2] / UNIT]
                } else {
                    [0.0; 3]
                };
                let root_pos_units = to_root.apply_units(local_units);
                let alive = fighting.is_none_or(|f| f.0.alive());
                let downed = fighting.is_some_and(|f| f.0.downed());
                let in_party =
                    avatar.is_some() || fighting.is_some_and(|f| f.0.mind.leader.is_some());
                if in_party {
                    total_party_bodies += 1;
                    if alive && !downed {
                        standing_party_bodies += 1;
                    }
                }
                if avatar.is_some_and(|a| a.0 == Seat(0)) {
                    party_view.leader = Some((id.0, cell_id));
                }
                party_view.entities.insert(
                    id.0,
                    ActiveEntityEntry {
                        id: id.0,
                        cell: cell_id,
                        root_pos_units,
                        alive,
                        downed,
                        in_party,
                        seat: avatar.map(|a| a.0),
                    },
                );
            }
        }

        // Universe-wide party defeat (`H5` / `S11`): defeated ONLY when EVERY party
        // member across ALL active cells is downed/dead!
        let universe_defeated = total_party_bodies > 0 && standing_party_bodies == 0;
        if universe_defeated {
            if self.campaign.lost.is_none() {
                self.campaign.lost = Some(self.campaign.clock.time_ms);
            }
        } else {
            self.campaign.lost = None;
        }

        let universe_paused =
            self.campaign.paused_by.is_some() || self.campaign.mod_pause.is_some();
        party_view.universe_paused = universe_paused;

        // Advance canonical universe clock ONCE (`B1` / `S12`): never N times!
        let effective_msec = if universe_paused { 0 } else { msec };
        let next_time_ms = self
            .campaign
            .clock
            .time_ms
            .saturating_add(u64::from(effective_msec));
        self.campaign.clock = Clock {
            tick,
            time_ms: next_time_ms,
            msec: effective_msec,
            reason,
        };

        // Build per-cell `PortalNeighborView` frozen at Step 1 (`H4`, `H9`, `B5`).
        let neighbor_views = self.build_portal_neighbor_views();

        // Pre-Step-2 injection of frozen universe views, clock, pause & overlay into every cell.
        let cell_ids: Vec<CellId> = self.cells.keys().copied().collect();
        for &cid in &cell_ids {
            let cell = self.cells.get_mut(&cid).expect("cell exists");
            let world = &mut cell.sim_mut().world;
            {
                let mut ps = world.resource_mut::<PartyState>();
                ps.paused_by = self.campaign.paused_by;
                ps.zero_dt = universe_paused;
            }
            world.resource_mut::<Lost>().0 = self.campaign.lost;
            world.resource_mut::<CampaignOverlay>().clear();
            *world.resource_mut::<UniversePartyView>() = party_view.clone();
            *world.resource_mut::<PortalNeighborView>() =
                neighbor_views.get(&cid).cloned().unwrap_or_default();
        }

        // =====================================================================
        // STEP 2: Step active CellWorlds in ascending CellId order
        // =====================================================================
        for &cid in &cell_ids {
            let ci = cell_inputs.remove(&cid).unwrap_or_default();
            let cell = self.cells.get_mut(&cid).expect("cell exists");
            if universe_paused {
                // Keep every cell's clock tick & paused state synchronized (`S12`)
                // without advancing `time_ms`!
                let mut clock = cell.sim_mut().world.resource_mut::<Clock>();
                clock.tick = tick;
                clock.time_ms = self.campaign.clock.time_ms;
                clock.msec = 0;
                clock.reason = reason;
            } else {
                let _ = cell.step(tick, &ci, effective_msec, reason);
                // Enforce canonical universe `time_ms` (never multiplied by N cells!).
                let mut clock = cell.sim_mut().world.resource_mut::<Clock>();
                clock.tick = tick;
                clock.time_ms = self.campaign.clock.time_ms;
                // Re-enforce universe defeat (`S11`) so an individual cell where only
                // one split-party seat went down cannot falsely trigger Game Over!
                cell.sim_mut().world.resource_mut::<Lost>().0 = self.campaign.lost;
            }
        }

        // =====================================================================
        // STEP 3: Drain CampaignIntents in canonical (CellId, seq) order & merge
        // =====================================================================
        self.merge_step3_intents(&cell_ids);

        // =====================================================================
        // STEP 4: Deterministic Entity Crossings (Avatars & Bolts, sorted)
        // =====================================================================
        if !universe_paused {
            let crossings = self.collect_and_apply_crossings();
            self.last_crossings = crossings;
        }

        // Sync universe-wide defeat post-step (`S11`) and take per-cell snapshots.
        self.rebuild_entity_index();
        let mut snapshots = BTreeMap::new();
        for &cid in &cell_ids {
            let snap = self.cells.get_mut(&cid).expect("cell exists").snapshot();
            snapshots.insert(cid, snap);
        }

        let universe_hash = self.compute_universe_hash(&snapshots);
        UniverseStep {
            tick,
            time_ms: self.campaign.clock.time_ms,
            primary_cell: self.primary_cell,
            snapshots,
            crossings: self.last_crossings.clone(),
            universe_hash,
        }
    }

    fn build_portal_neighbor_views(&mut self) -> BTreeMap<CellId, PortalNeighborView> {
        let mut views: BTreeMap<CellId, PortalNeighborView> = BTreeMap::new();
        if self.portals.is_empty() {
            return views;
        }
        // Snapshot each active cell's level, door states, and entity poses once.
        struct CellCache {
            level: Arc<CombatLevel>,
            door_states: Vec<u8>,
            entities: Vec<(SimId, [f32; 3], bool, sim_world::object::Side)>,
        }
        let mut caches: BTreeMap<CellId, CellCache> = BTreeMap::new();
        for (&cid, cell) in &mut self.cells {
            let world = &mut cell.sim_mut().world;
            let level = Arc::new(world.resource::<CombatLevel>().clone());
            let mut entities = Vec::new();
            let mut q = world.query::<(&Id, Option<&Avatar>, &Player, &Fighting)>();
            for (id, avatar, player, fighting) in q.iter(world) {
                let side = sim_world::object::Side {
                    id: id.0.0,
                    faction: fighting.0.faction.unwrap_or(0),
                    party: avatar.is_some() || fighting.0.mind.leader.is_some(),
                };
                entities.push((id.0, player.0.origin, fighting.0.alive(), side));
            }
            caches.insert(
                cid,
                CellCache {
                    level,
                    door_states: Vec::new(),
                    entities,
                },
            );
        }

        for portal in &self.portals {
            if !portal.open {
                continue;
            }
            for &(src, dst, min, max) in &[
                (
                    portal.cell_a,
                    portal.cell_b,
                    portal.a_to_b_min_units,
                    portal.a_to_b_max_units,
                ),
                (
                    portal.cell_b,
                    portal.cell_a,
                    portal.b_to_a_min_units,
                    portal.b_to_a_max_units,
                ),
            ] {
                let (Some(dst_cache), Some(to_neighbor), Some(from_neighbor)) = (
                    caches.get(&dst),
                    frame_xform(&self.frames, src, dst),
                    frame_xform(&self.frames, dst, src),
                ) else {
                    continue;
                };
                let portal_entry_units = [
                    0.5 * (min[0] + max[0]),
                    0.5 * (min[1] + max[1]),
                    0.5 * (min[2] + max[2]),
                ];
                let seam_entities = dst_cache
                    .entities
                    .iter()
                    .map(|&(id, pos_dst, alive, side)| SeamEntityPose {
                        id,
                        cell: dst,
                        pos_in_observer_units: from_neighbor.apply_units(pos_dst),
                        alive,
                        side,
                    })
                    .collect();
                views
                    .entry(src)
                    .or_default()
                    .neighbors
                    .push(PortalNeighbor {
                        portal_id: portal.id,
                        neighbor_cell: dst,
                        to_neighbor,
                        from_neighbor,
                        portal_entry_units,
                        level: Arc::clone(&dst_cache.level),
                        door_states: dst_cache.door_states.clone(),
                        seam_entities,
                    });
            }
        }
        views
    }

    fn merge_step3_intents(&mut self, cell_ids: &[CellId]) {
        // Drain intents in strict ascending CellId order (`B1` / `S1`).
        let mut all_intents: Vec<(CellId, CampaignIntent)> = Vec::new();
        for &cid in cell_ids {
            if let Some(cell) = self.cells.get_mut(&cid) {
                let mut overlay = cell.sim_mut().world.resource_mut::<CampaignOverlay>();
                for intent in overlay.intents.drain(..) {
                    all_intents.push((cid, intent));
                }
                overlay.clear();
            }
        }
        if all_intents.is_empty() {
            return;
        }
        for (_cid, intent) in all_intents {
            match intent {
                CampaignIntent::SetGlobalNumber { name, value } => {
                    crate::script::set_global(&mut self.campaign.scripts.numbers, &name, value);
                }
                CampaignIntent::AddGlobalNumber { name, delta } => {
                    let cur = crate::script::global(&self.campaign.scripts.numbers, &name)
                        .copied()
                        .unwrap_or(0);
                    crate::script::set_global(
                        &mut self.campaign.scripts.numbers,
                        &name,
                        cur.saturating_add(delta),
                    );
                }
                CampaignIntent::SetGlobalBool { name, value } => {
                    crate::script::set_global(&mut self.campaign.scripts.booleans, &name, value);
                }
                CampaignIntent::SetGlobalString { name, value } => {
                    crate::script::set_global(&mut self.campaign.scripts.strings, &name, value);
                }
                CampaignIntent::SetGlobalLocation {
                    name,
                    cell,
                    pos,
                    facing,
                } => {
                    crate::script::set_global(
                        &mut self.campaign.scripts.places,
                        &name,
                        (pos, facing),
                    );
                    self.campaign
                        .scripts
                        .place_cells
                        .insert(name.to_ascii_lowercase(), cell);
                }
                CampaignIntent::GoldDelta(delta) => {
                    self.campaign.scripts.gold =
                        self.campaign.scripts.gold.saturating_add(delta).max(0);
                }
                CampaignIntent::ResourceDelta {
                    components,
                    chemicals,
                } => {
                    self.campaign.scripts.components = self
                        .campaign
                        .scripts
                        .components
                        .saturating_add(components)
                        .max(0);
                    self.campaign.scripts.chemicals = self
                        .campaign
                        .scripts
                        .chemicals
                        .saturating_add(chemicals)
                        .max(0);
                }
                CampaignIntent::SetCostMultiplier {
                    base_item,
                    multiplier,
                } => {
                    self.campaign
                        .scripts
                        .cost_multipliers
                        .insert(base_item, multiplier);
                }
                CampaignIntent::MarkSeenTemplate(tpl) => {
                    self.campaign
                        .scripts
                        .seen_templates
                        .insert(tpl.to_ascii_lowercase());
                }
                CampaignIntent::JournalUpdate { tag, state } => {
                    let key = tag.to_ascii_lowercase();
                    self.campaign.scripts.journal.retain(|(t, _)| t != &key);
                    self.campaign.scripts.journal.push((key, state));
                }
                CampaignIntent::XpAward { holder, delta } => {
                    let entry = self.campaign.scripts.xp.entry(holder).or_insert(0);
                    *entry = entry.saturating_add(delta).max(0);
                }
                CampaignIntent::UnlockGalaxyPlanet { planet, selectable } => {
                    self.campaign.scripts.galaxy.available.insert(planet);
                    if selectable {
                        self.campaign.scripts.galaxy.selectable.insert(planet);
                    }
                }
                CampaignIntent::SetTransit { module, disabled } => {
                    self.campaign
                        .scripts
                        .transit
                        .insert(module.to_ascii_lowercase(), disabled);
                }
                CampaignIntent::QueueMovie { resref, skippable } => {
                    self.campaign.scripts.movies.push((resref, skippable));
                }
                CampaignIntent::SetUnescapable {
                    module,
                    unescapable,
                } => {
                    let key = module.to_ascii_lowercase();
                    if unescapable {
                        self.campaign.scripts.unescapable.insert(key);
                    } else {
                        self.campaign.scripts.unescapable.remove(&key);
                    }
                }
                CampaignIntent::MarkSpawned(module) => {
                    self.campaign
                        .scripts
                        .spawned
                        .insert(module.to_ascii_lowercase());
                }
                CampaignIntent::SetCreditsStarted(started) => {
                    self.campaign.scripts.credits_started = started;
                }
                CampaignIntent::KvWrite {
                    mod_id,
                    sync,
                    key,
                    value,
                } => match value {
                    Some(v) => {
                        let _ = self.campaign.mod_kv.set(&mod_id, sync, &key, v);
                    }
                    None => {
                        let _ = self.campaign.mod_kv.remove(&mod_id, sync, &key);
                    }
                },
                CampaignIntent::EmitModEvent(ev) => {
                    self.campaign.deferred_mod_events.push(ev);
                }
                CampaignIntent::RequestPauseNextTick { by, pause } => {
                    self.campaign.paused_by = if pause { by } else { None };
                }
                CampaignIntent::CrossCellRangedEffect {
                    target_cell,
                    attacker,
                    target,
                    damage,
                    knockdown_ms,
                    ..
                } => {
                    if let Some(cell) = self.cells.get_mut(&target_cell) {
                        let now_ms = self.campaign.clock.time_ms;
                        let world = &mut cell.sim_mut().world;
                        let mut q = world.query::<(&Id, &mut Fighting)>();
                        for (id, mut fighting) in q.iter_mut(world) {
                            if id.0 == target && fighting.0.alive() {
                                fighting.0.hp = (fighting.0.hp - damage).max(0);
                                fighting.0.last_attacker = Some((attacker, now_ms));
                                if knockdown_ms > 0 {
                                    fighting.0.knock_down(now_ms, knockdown_ms);
                                }
                            }
                        }
                    }
                }
                CampaignIntent::AdjustReputation { .. }
                | CampaignIntent::GameComponentWrite { .. }
                | CampaignIntent::RequestStartNewModule { .. } => {}
            }
        }
        // Propagate merged campaign script globals & gold back to all active cells.
        for &cid in cell_ids {
            if let Some(cell) = self.cells.get_mut(&cid) {
                cell.apply_campaign(&self.campaign);
            }
        }
    }

    /// Detects Avatars & Bolts crossing open `PortalSpec` boundaries and migrates
    /// them deterministically in sorted `(target_cell, source_cell, sim_id)` order (`S10`).
    fn collect_and_apply_crossings(&mut self) -> Vec<CrossingEntry> {
        if self.portals.is_empty() || self.cells.len() < 2 {
            return Vec::new();
        }
        let mut crossings: Vec<CrossingEntry> = Vec::new();
        let active_set: BTreeSet<CellId> = self.cells.keys().copied().collect();

        for (&src_cell, cell) in &mut self.cells {
            let world = &mut cell.sim_mut().world;
            let now_ms = world.resource::<Clock>().time_ms;
            // Collect crossing avatars (deferring active ForceLeapArc / LinkCrossing per `B2`).
            let active_leaps: BTreeSet<u32> = world
                .resource::<crate::world::ground_nav::ActiveForceLeaps>()
                .0
                .keys()
                .copied()
                .collect();
            let active_links: BTreeSet<u32> = world
                .resource::<crate::world::ground_nav::ActiveLinkCrossings>()
                .0
                .keys()
                .copied()
                .collect();

            let mut q = world.query::<(&Id, Option<&Avatar>, Option<&Player>, Option<&Bolt>)>();
            for (id, avatar, player, bolt) in q.iter(world) {
                let pos_units = if let (Some(_), Some(p)) = (avatar, player) {
                    if active_leaps.contains(&id.0.0) || active_links.contains(&id.0.0) {
                        continue;
                    }
                    p.0.origin
                } else if let Some(b) = bolt {
                    b.0.at(now_ms)
                } else {
                    continue;
                };
                for portal in &self.portals {
                    if let Some(dst_cell) = portal.crossing_target(src_cell, pos_units)
                        && active_set.contains(&dst_cell)
                    {
                        crossings.push(CrossingEntry {
                            target_cell: dst_cell,
                            source_cell: src_cell,
                            sim_id: id.0,
                            portal_id: portal.id,
                        });
                        break;
                    }
                }
            }
        }

        // Canonical sort order guarantees identical outcomes on simultaneous head-on crossings (`S10`)!
        crossings.sort();

        // Phase A: Extract ALL crossing entities from their source cells BEFORE inserting
        // into destination cells so reciprocal head-on crossings (`A -> B` and `B -> A`)
        // never interfere with each other (`S10`)!
        struct ExtractedEntity {
            entry: CrossingEntry,
            entity_state: EntityState,
            rehomed_history: Option<sim_world::RehomedHistory>,
            all_peers_comp: Vec<sim_world::components::ComponentSection>,
            authority_comp: Vec<sim_world::components::ComponentSection>,
        }

        let mut extracted: Vec<ExtractedEntity> = Vec::with_capacity(crossings.len());
        for &entry in &crossings {
            let Some(xform) = frame_xform(&self.frames, entry.source_cell, entry.target_cell)
            else {
                continue;
            };
            let Some(src) = self.cells.get_mut(&entry.source_cell) else {
                continue;
            };
            let Some(mut state) = src.sim_mut().entity_state(entry.sim_id) else {
                continue;
            };
            // Rebase every spatial coordinate cleanly via exact `frame_xform` (`M7`, `B2`)!
            state.position = xform.apply_metres(state.position, f64::from(UNIT));
            if let Some(p) = &mut state.player {
                p.origin = xform.apply_units(p.origin);
                p.takeoff_z = xform.apply_z_units(p.takeoff_z);
            }
            if let Some(m) = &mut state.missile {
                m.base = xform.apply_units(m.base);
            }

            // Remove entity from source ECS world and extract its lag-comp History & Entity components.
            let src_world = &mut src.sim_mut().world;
            let mut q = src_world.query::<(bevy_ecs::prelude::Entity, &Id)>();
            let ecs_ent = q
                .iter(src_world)
                .find(|(_, id)| id.0 == entry.sim_id)
                .map(|(e, _)| e);
            if let Some(e) = ecs_ent {
                src_world.despawn(e);
            }
            let rehomed_history = src_world.resource_mut::<History>().take_and_rebase(
                entry.sim_id,
                xform,
                f64::from(UNIT),
            );
            let (all_peers_comp, authority_comp) = src_world
                .resource_mut::<ModComponentTables>()
                .take_non_game_entities(|id| id == entry.sim_id);

            extracted.push(ExtractedEntity {
                entry,
                entity_state: state,
                rehomed_history,
                all_peers_comp,
                authority_comp,
            });
        }

        // Phase B: Insert all extracted entities into their destination cells.
        for item in extracted {
            let dst_id = item.entry.target_cell;
            let Some(dst) = self.cells.get_mut(&dst_id) else {
                continue;
            };
            let dst_world = &mut dst.sim_mut().world;
            // Ensure `NextId` watermark stays strictly above any migrated entity ID (`B3`).
            let next_id_res = dst_world.resource::<NextId>().0;
            if item.entity_state.id.0 >= next_id_res {
                dst_world.resource_mut::<NextId>().0 = item.entity_state.id.0.saturating_add(1);
            }
            let mut spawned = dst_world.spawn(Id(item.entity_state.id));
            match item.entity_state.kind {
                Kind::Avatar(seat) => {
                    spawned.insert(Avatar(seat));
                }
                Kind::Missile => {}
                _ => {}
            }
            if let Some(player) = item.entity_state.player {
                spawned.insert(Player(player));
            }
            if let Some(fighter) = item.entity_state.fighter {
                spawned.insert(Fighting(fighter));
            }
            if let Some(sheet) = item.entity_state.sheet {
                spawned.insert(sim_world::PlayerSheet(sheet));
            }
            if let Some(missile) = item.entity_state.missile {
                spawned.insert(Bolt(missile));
            }
            if let Some(hist) = item.rehomed_history {
                dst_world
                    .resource_mut::<History>()
                    .insert_rehomed(item.entry.sim_id, hist);
            }
            {
                let mut tables = dst_world.resource_mut::<ModComponentTables>();
                tables.insert_sections(&item.all_peers_comp, ComponentSync::AllPeers);
                tables.insert_sections(&item.authority_comp, ComponentSync::AuthorityOnly);
            }
        }

        crossings
    }

    fn compute_universe_hash(&self, snapshots: &BTreeMap<CellId, Snapshot>) -> SnapshotHash {
        let mut hasher = blake3::Hasher::new();
        hasher.update(b"kjk-universe-hash-v1\0");
        hasher.update(&self.campaign.clock.tick.to_le_bytes());
        hasher.update(&self.campaign.clock.time_ms.to_le_bytes());
        hasher.update(&self.campaign.scripts.gold.to_le_bytes());
        hasher.update(&u8::from(self.campaign.paused_by.is_some()).to_le_bytes());
        hasher.update(&(snapshots.len() as u32).to_le_bytes());
        for (&cid, snap) in snapshots {
            hasher.update(&cid.0.to_le_bytes());
            hasher.update(&snap.hash().0);
        }
        SnapshotHash(*hasher.finalize().as_bytes())
    }
}
