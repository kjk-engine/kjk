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
use sim_core::{CellId, LocalOwnerKey, SimId, SimRng, SnapshotHash};
use sim_world::history::History;
use sim_world::party::PartyState;
use sim_world::universe_views::{
    ActiveEntityEntry, CampaignIntent, CampaignOverlay, PortalNeighbor, PortalNeighborView,
    SeamEntityPose, UniversePartyView,
};
use sim_world::{
    Avatar, Away, Benched, Bolt, Clock, CombatLevel, Fighting, Id, NextId, Object, Placed, Player,
    PlayerSheet, Streams,
};

use crate::action::{Action, ActionRoute};
use crate::campaign::CampaignState;
use crate::cell_world::CellWorld;
use crate::components::ModComponentTables;
use crate::input::{Seat, TickInput};
use crate::install::InstallError;
use crate::script::CellScriptState;
use crate::snapshot::{Kind, Snapshot};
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
    stashed_cells: crate::universe_stash::IncrementalStash,
    seat_cells: BTreeMap<Seat, CellId>,
    primary_cell: CellId,
    last_crossings: Vec<CrossingEntry>,
    /// Tracks which cell currently holds each entity ID (updated every Step 1 & Step 4).
    entity_cells: BTreeMap<SimId, CellId>,
    /// Winning `StartNewModule` universe transition barrier `(module, waypoint)` (`M4-14`).
    pending_module_transition: Option<(String, String)>,
    /// Last synced `(all_peers_gen, authority_gen)` per active cell (`B3` — skips
    /// redundant Game-component syncs and preserves `SharedSections` caches!).
    last_comp_gens: BTreeMap<CellId, (u64, u64)>,
    /// Per-entity tick deadline preventing immediate portal bounce-back (`M7`).
    crossing_cooldown: BTreeMap<SimId, u64>,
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
            stashed_cells: crate::universe_stash::IncrementalStash::default(),
            seat_cells: BTreeMap::new(),
            primary_cell: cell_id,
            last_crossings: Vec::new(),
            entity_cells: BTreeMap::new(),
            pending_module_transition: None,
            last_comp_gens: BTreeMap::new(),
            crossing_cooldown: BTreeMap::new(),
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

    pub fn stashed_cells(&self) -> &crate::universe_stash::IncrementalStash {
        &self.stashed_cells
    }

    pub fn incremental_stash(&self) -> &crate::universe_stash::IncrementalStash {
        &self.stashed_cells
    }

    pub fn incremental_stash_mut(&mut self) -> &mut crate::universe_stash::IncrementalStash {
        &mut self.stashed_cells
    }

    pub fn universe_seed(&self) -> u64 {
        self.universe_seed
    }

    pub(crate) fn replace_allocator(&mut self, alloc: CampaignIdAllocator) {
        self.id_allocator = alloc;
    }

    pub(crate) fn replace_frames_and_portals(
        &mut self,
        frames: BTreeMap<CellId, CellFrame>,
        portals: Vec<PortalSpec>,
    ) {
        self.frames = frames;
        self.portals = portals;
    }

    pub(crate) fn replace_incremental_stash(
        &mut self,
        stash: crate::universe_stash::IncrementalStash,
    ) {
        self.stashed_cells = stash;
    }

    pub(crate) fn insert_restored_cell(
        &mut self,
        cell_id: CellId,
        frame: CellFrame,
        cell: CellWorld,
    ) {
        self.stashed_cells.remove(&cell_id);
        self.frames.insert(cell_id, frame);
        self.cells.insert(cell_id, cell);
        self.rebuild_entity_index();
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

    /// Returns the winning `(module, waypoint)` if a `StartNewModule` universe
    /// transition barrier was triggered (`M4-14`).
    pub fn pending_module_transition(&self) -> Option<(&str, &str)> {
        self.pending_module_transition
            .as_ref()
            .map(|(m, w)| (m.as_str(), w.as_str()))
    }

    /// Clears `pending_module_transition` once the host consumes the transition barrier.
    pub fn take_pending_module_transition(&mut self) -> Option<(String, String)> {
        self.pending_module_transition.take()
    }

    /// Checks line-of-sight across an open portal seam using BOTH cells' static
    /// collision geometry and Step 1 door states (`H9` / `M4-7`).
    pub fn check_cross_seam_los(
        &self,
        src_cell: CellId,
        from_units: [f32; 3],
        target_id: SimId,
    ) -> bool {
        let Some(src) = self.cells.get(&src_cell) else {
            return false;
        };
        let pn = src.sim().world.resource::<PortalNeighborView>();
        let Some((nbr, pose)) = pn.find_entity(target_id) else {
            return false;
        };
        let src_level = src.sim().world.resource::<CombatLevel>();
        let portal_pt = [
            nbr.portal_entry_units[0],
            nbr.portal_entry_units[1],
            from_units[2],
        ];
        if !src_level.sees(None, from_units, portal_pt) {
            return false;
        }
        let nbr_from = nbr.to_neighbor.apply_units(portal_pt);
        let nbr_to = nbr.to_neighbor.apply_units([
            pose.pos_in_observer_units[0],
            pose.pos_in_observer_units[1],
            pose.pos_in_observer_units[2] + 36.0,
        ]);
        let nbr_doors = (!nbr.door_states.is_empty()).then_some(nbr.door_states.as_slice());
        nbr.level.sees(nbr_doors, nbr_from, nbr_to)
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

    /// Spawns a non-party NPC creature (`Object` + `Player` + `Fighting`) in `cell_id`
    /// and registers its `ObjectData` in `Module::instances` (`S2` / multi-cell fixtures).
    #[allow(clippy::too_many_arguments)]
    pub fn spawn_npc_in_cell(
        &mut self,
        cell_id: CellId,
        sim_id: SimId,
        tag: &str,
        template: &str,
        origin_units: [f32; 3],
        hp: i32,
        faction: u8,
    ) -> bool {
        let Some(cell) = self.cells.get_mut(&cell_id) else {
            return false;
        };
        let world = &mut cell.sim_mut().world;
        let pos_m = [
            origin_units[0] * UNIT,
            origin_units[1] * UNIT,
            origin_units[2] * UNIT,
        ];
        let mut facts =
            crate::module::ObjectData::bare(crate::module::ObjectKind::Creature, tag, pos_m);
        facts.template = template.to_string();
        let facts = Arc::new(facts);
        let obj_idx = world
            .resource_mut::<crate::world::Module>()
            .instances
            .insert_rehomed(
                crate::module::ObjectKind::Creature,
                template.to_string(),
                0.0,
                Some(Arc::clone(&facts)),
            );
        let ps = crate::motion::MotionState::standing(origin_units, 0.0);
        let mut fighter = crate::combat::fighter::Fighter::fresh((hp / 100).max(1) as u16, 100);
        fighter.hp = hp;
        fighter.faction = Some(faction);
        world.spawn((
            Id(sim_id),
            Object {
                kind: crate::module::ObjectKind::Creature,
                index: obj_idx,
                state: crate::snapshot::ObjectState::default(),
                facts: Some(facts),
            },
            Player(ps),
            Fighting(fighter),
        ));
        if let Some(blk) = self
            .id_allocator
            .latest_lease(cell_id, LeaseCounterKind::EntityId)
        {
            let sid = u64::from(sim_id.0);
            if sid >= blk.start && sid < blk.end_exclusive {
                let next_id_res = world.resource::<NextId>().0;
                if sim_id.0 >= next_id_res {
                    world.resource_mut::<NextId>().0 = sim_id.0.saturating_add(1);
                }
            }
        }
        self.entity_cells.insert(sim_id, cell_id);
        true
    }

    /// Queues a [`CampaignIntent`] into `cell_id`'s [`CampaignOverlay`].
    pub fn queue_cell_intent(&mut self, cell_id: CellId, intent: CampaignIntent) -> bool {
        let Some(cell) = self.cells.get_mut(&cell_id) else {
            return false;
        };
        cell.sim_mut()
            .world
            .resource_mut::<CampaignOverlay>()
            .push(intent);
        true
    }

    /// Flushes all pending per-cell [`CampaignOverlay`] intents through canonical
    /// Step 3 `(CellId, seq)` merge and Game-component sync.
    pub fn flush_pending_intents(&mut self) {
        let cell_ids: Vec<CellId> = self.cells.keys().copied().collect();
        self.merge_step3_intents(&cell_ids);
        self.sync_game_components_step3(&cell_ids);
    }

    /// Reads an active cell's [`crate::script::State`].
    pub fn cell_script_state(&self, cell_id: CellId) -> Option<&crate::script::State> {
        Some(
            &self
                .cells
                .get(&cell_id)?
                .sim()
                .world
                .resource::<Scripts>()
                .state,
        )
    }

    /// Mutably accesses an active cell's [`crate::script::State`] via closure.
    pub fn with_cell_script_state_mut<R>(
        &mut self,
        cell_id: CellId,
        f: impl FnOnce(&mut crate::script::State) -> R,
    ) -> Option<R> {
        let cell = self.cells.get_mut(&cell_id)?;
        let mut scripts = cell.sim_mut().world.resource_mut::<Scripts>();
        Some(f(&mut scripts.state))
    }

    /// Returns the registered `Module::instances` tag for `Object` entity `sim_id` in `cell_id`.
    pub fn cell_instance_tag(&mut self, cell_id: CellId, sim_id: SimId) -> Option<String> {
        let world = &mut self.cells.get_mut(&cell_id)?.sim_mut().world;
        let mut q = world.query::<(&Id, &Object)>();
        let idx = q
            .iter(world)
            .find(|(id, _)| id.0 == sim_id)
            .map(|(_, obj)| obj.index)?;
        world
            .resource::<crate::world::Module>()
            .instances
            .get(idx)
            .map(|f| f.tag.clone())
    }

    /// Inserts or removes an active [`crate::world::ground_nav::ForceLeapArc`] on `actor` in `cell_id`.
    pub fn set_force_leap_arc(
        &mut self,
        cell_id: CellId,
        actor: SimId,
        arc: Option<crate::world::ground_nav::ForceLeapArc>,
    ) -> bool {
        let Some(cell) = self.cells.get_mut(&cell_id) else {
            return false;
        };
        let mut leaps = cell
            .sim_mut()
            .world
            .resource_mut::<crate::world::ground_nav::ActiveForceLeaps>();
        match arc {
            Some(a) => {
                leaps.0.insert(actor.0, a);
            }
            None => {
                leaps.0.remove(&actor.0);
            }
        }
        true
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

    /// Step 1 low-watermark lease refill (`B3`): if any active cell is within
    /// `256` IDs of exhausting its current leased block for any of the 4 shared
    /// monotonic counters, deterministically lease a fresh disjoint block in
    /// ascending `CellId` order so counters can never collide across cells.
    fn refill_exhausted_leases(&mut self) {
        const LOW_WATERMARK: u64 = 256;
        let cell_ids: Vec<CellId> = self.cells.keys().copied().collect();
        for cid in cell_ids {
            let (cur_ent, cur_item, cur_eff, cur_ord) = {
                let cell = self.cells.get(&cid).unwrap();
                let world = &cell.sim().world;
                let scripts = world.resource::<Scripts>();
                (
                    u64::from(world.resource::<NextId>().0),
                    u64::from(scripts.state.next_item),
                    u64::from(scripts.state.next_effect),
                    scripts.state.next,
                )
            };

            let needs_ent = self
                .id_allocator
                .latest_lease(cid, LeaseCounterKind::EntityId)
                .is_none_or(|b| b.remaining(cur_ent) < LOW_WATERMARK);
            let needs_item = self
                .id_allocator
                .latest_lease(cid, LeaseCounterKind::ItemId)
                .is_none_or(|b| b.remaining(cur_item) < LOW_WATERMARK);
            let needs_eff = self
                .id_allocator
                .latest_lease(cid, LeaseCounterKind::EffectId)
                .is_none_or(|b| b.remaining(cur_eff) < LOW_WATERMARK);
            let needs_ord = self
                .id_allocator
                .latest_lease(cid, LeaseCounterKind::DeferredOrder)
                .is_none_or(|b| b.remaining(cur_ord) < LOW_WATERMARK);

            if needs_ent
                && let Ok(blk) = self.id_allocator.lease(cid, LeaseCounterKind::EntityId)
                && let Some(cell) = self.cells.get_mut(&cid)
            {
                let world = &mut cell.sim_mut().world;
                let cur = world.resource::<NextId>().0;
                world.resource_mut::<NextId>().0 = cur.max(blk.start as u32);
            }
            if needs_item
                && let Ok(blk) = self.id_allocator.lease(cid, LeaseCounterKind::ItemId)
                && let Some(cell) = self.cells.get_mut(&cid)
            {
                let mut scripts = cell.sim_mut().world.resource_mut::<Scripts>();
                scripts.state.next_item = scripts.state.next_item.max(blk.start as u32);
            }
            if needs_eff
                && let Ok(blk) = self.id_allocator.lease(cid, LeaseCounterKind::EffectId)
                && let Some(cell) = self.cells.get_mut(&cid)
            {
                let mut scripts = cell.sim_mut().world.resource_mut::<Scripts>();
                scripts.state.next_effect = scripts.state.next_effect.max(blk.start as u32);
            }
            if needs_ord
                && let Ok(blk) = self
                    .id_allocator
                    .lease(cid, LeaseCounterKind::DeferredOrder)
                && let Some(cell) = self.cells.get_mut(&cid)
            {
                let mut scripts = cell.sim_mut().world.resource_mut::<Scripts>();
                scripts.state.next = scripts.state.next.max(blk.start);
            }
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
            let (snap, cell_scripts) = stashed.decompress().map_err(|e| e.to_string())?;
            let mut restored =
                CellWorld::from_snapshot(cell_id, &snap, level).map_err(|e| e.to_string())?;
            {
                let world = &mut restored.sim_mut().world;
                let mut streams = world.resource_mut::<Streams>();
                streams.shared = stashed.shared_rng;
                streams.authority = stashed.authority_rng;
                let mut scripts = world.resource_mut::<Scripts>();
                scripts.state = crate::script::State::join_campaign_cell(
                    self.campaign.scripts.clone(),
                    cell_scripts,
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
        let module_name = cell.sim().level().name().to_string();
        let entry = crate::universe_stash::StashedCellEntry::compress(
            cell_id,
            frame,
            module_name,
            &snapshot,
            &cell_scripts,
            shared_rng,
            authority_rng,
        );
        self.stashed_cells.insert(entry);
        if self.primary_cell == cell_id
            && let Some(&first) = self.cells.keys().next()
        {
            self.primary_cell = first;
        }
        self.rebuild_entity_index();
        Ok(())
    }

    /// Rebases `cell_id`'s frame origin by `delta_units_256` and bumps `rebase_count`.
    pub fn rebase_frame(&mut self, cell_id: CellId, delta_units_256: [i64; 3]) -> bool {
        let Some(frame) = self.frames.get_mut(&cell_id) else {
            return false;
        };
        for (dst, &d) in frame
            .origin_units_256
            .iter_mut()
            .zip(delta_units_256.iter())
        {
            *dst = dst.saturating_add(d);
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
        self.step_with_order(tick, input, msec, reason, false)
    }

    /// Executes one full deterministic universe tick, optionally stepping Step 2
    /// cells in reversed `CellId` order to test order-independence (`S1`, `S4`, `M4-5`).
    pub fn step_with_order(
        &mut self,
        tick: u64,
        input: &TickInput,
        msec: u32,
        reason: StepReason,
        reverse_step2_order: bool,
    ) -> UniverseStep {
        self.last_crossings.clear();

        if !self.mode.is_multi_cell() && self.cells.len() == 1 {
            let cell_id = self.primary_cell;
            let snap = self
                .cells
                .get_mut(&cell_id)
                .expect("primary cell present")
                .step(tick, input, msec, reason);
            // M2 (Opus review): avoid O(campaign_size) `extract_campaign()` +
            // `rebuild_entity_index()` on every single-cell tick! Sync only the
            // lightweight clock & pause fields (24 bytes).
            let world = &self.cells[&cell_id].sim().world;
            self.campaign.clock = *world.resource::<Clock>();
            self.campaign.paused_by = world.resource::<PartyState>().paused_by;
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
        // STEP 1: Universe Authority — Leases, Band Rule, Clock, Pause, Routing
        // =====================================================================
        self.refill_exhausted_leases();
        self.rebuild_entity_index();
        // Single-Authority Portal Band Rule (`B5` / `S4`): pull engaged melee /
        // saber-lock / grapple / Force-Grip fighters (or hostile fighters within
        // melee seam-band range) into the deterministic `portal.band_owner()` cell
        // BEFORE Step 2 runs, and pin them in `band_owner()` during Step 4!
        let (band_crossings, band_pinned) = self.enforce_single_authority_portal_band();
        if !band_crossings.is_empty() {
            self.rebuild_entity_index();
        }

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
        let mut party_view = UniversePartyView {
            seat_cells: self.seat_cells.clone(),
            ..Default::default()
        };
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
            // B2 (Opus review): stamp the active cell ID so every `Delayed`,
            // `Pending`, and `Action::Code` created in Step 2 records its true origin!
            world.resource_mut::<Scripts>().state.current_cell = cid;
            // Note: Step 3 drains every cell's `CampaignOverlay` at the end of each
            // tick; do NOT clear it here so intents queued via `queue_cell_intent`
            // right before `step()` are merged in Step 3 rather than dropped!
            let mut pv_for_cell = party_view.clone();
            pv_for_cell.local_cell = cid;
            *world.resource_mut::<UniversePartyView>() = pv_for_cell;
            *world.resource_mut::<PortalNeighborView>() = neighbor_views
                .get(&cid)
                .cloned()
                .unwrap_or_else(PortalNeighborView::default);
        }

        // =====================================================================
        // STEP 2: Step active CellWorlds (canonical or reversed test order)
        // =====================================================================
        let mut step2_ids = cell_ids.clone();
        if reverse_step2_order {
            step2_ids.reverse();
        }
        for &cid in &step2_ids {
            let ci = cell_inputs.remove(&cid).unwrap_or_else(TickInput::default);
            let cell = self.cells.get_mut(&cid).expect("cell exists");
            if universe_paused {
                // B4 (Opus review): if this cell received pause-safe actions (e.g. Classic
                // RTwP queued combat/medpac/stance commands), run a zero-time step (`msec = 0`)
                // identically to single-cell play so pause-and-queue inputs are never dropped!
                if !ci.actions().is_empty() {
                    let _ = cell.step(tick, &ci, 0, reason);
                }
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
        self.sync_game_components_step3(&cell_ids);
        self.cleanup_unloaded_origin_closures(&cell_ids);

        // =====================================================================
        // STEP 4: Deterministic Entity Crossings (Avatars, NPCs & Bolts, sorted)
        // =====================================================================
        let mut crossings = band_crossings;
        if !universe_paused {
            crossings.extend(self.collect_and_apply_crossings(&band_pinned));
        }
        self.last_crossings = crossings;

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
        #[derive(Clone, Copy)]
        struct CachedSeamEntity {
            id: SimId,
            pos_dst: [f32; 3],
            alive: bool,
            hp: i32,
            max_hp: i32,
            life: u8,
            side: sim_world::object::Side,
        }
        struct CellCache {
            level: Arc<CombatLevel>,
            door_states: Vec<u8>,
            entities: Vec<CachedSeamEntity>,
        }
        let mut caches: BTreeMap<CellId, CellCache> = BTreeMap::new();
        for (&cid, cell) in &mut self.cells {
            // Capture real Step 1 door states (`H9` / `M4-7`) so same-tick closing doors
            // block cross-seam LOS & thrown sabers cleanly!
            let static_lvl = cell.sim().level().clone();
            let world = &mut cell.sim_mut().world;
            let level = Arc::new(world.resource::<CombatLevel>().clone());
            let door_states = {
                let mut dq = world.query::<&Object>();
                static_lvl
                    .states(dq.iter(world).map(|o| (o.index, &o.state)))
                    .unwrap_or_else(Vec::new)
            };
            let mut entities = Vec::new();
            let mut q = world.query::<(
                &Id,
                Option<&Avatar>,
                &Player,
                &Fighting,
                Option<&PlayerSheet>,
            )>();
            for (id, avatar, player, fighting, sheet) in q.iter(world) {
                let side = sim_world::object::Side {
                    id: id.0.0,
                    faction: fighting.0.faction.unwrap_or(0),
                    party: avatar.is_some() || fighting.0.mind.leader.is_some(),
                };
                // M10 (Opus review): carry real hp / max_hp / life so cross-seam AI
                // never sees synthetic 100/100 values!
                let life = match fighting.0.life {
                    sim_world::combat::Life::Alive => 0,
                    sim_world::combat::Life::Downed => 1,
                    sim_world::combat::Life::Dead => 2,
                };
                let max_hp = sheet.map_or(fighting.0.hp.max(100), |s| i32::from(s.0.max_hp) * 100);
                entities.push(CachedSeamEntity {
                    id: id.0,
                    pos_dst: player.0.origin,
                    alive: fighting.0.alive(),
                    hp: fighting.0.hp,
                    max_hp,
                    life,
                    side,
                });
            }
            caches.insert(
                cid,
                CellCache {
                    level,
                    door_states,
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
                    .map(|e| SeamEntityPose {
                        id: e.id,
                        cell: dst,
                        pos_in_observer_units: from_neighbor.apply_units(e.pos_dst),
                        alive: e.alive,
                        hp: e.hp,
                        max_hp: e.max_hp,
                        life: e.life,
                        side: e.side,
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
        // B1 + B4 (Opus review): fold direct per-cell campaign changes (gold delta,
        // newly queued `DeferredModEvents`, and `ModPauseState`) in deterministic
        // ascending `CellId` order BEFORE applying overlay intents so no direct
        // cell mutation is ever wiped when another cell sets a global!
        let base_gold = self.campaign.scripts.gold;
        let base_mod_events_len = self.campaign.deferred_mod_events.len();
        let base_mod_pause = self.campaign.mod_pause;
        let mut gold_delta_sum: i32 = 0;
        let mut extra_mod_events: Vec<sim_core::cold_cx::DeferredModEvent> = Vec::new();
        let mut new_mod_pause = base_mod_pause;
        let mut campaign_dirty = false;

        // Drain intents in strict ascending CellId order (`B1` / `S1`).
        let mut all_intents: Vec<(CellId, CampaignIntent)> = Vec::new();
        for &cid in cell_ids {
            if let Some(cell) = self.cells.get_mut(&cid) {
                let world = &mut cell.sim_mut().world;
                let cell_gold = world.resource::<Scripts>().state.gold;
                if cell_gold != base_gold {
                    gold_delta_sum =
                        gold_delta_sum.saturating_add(cell_gold.saturating_sub(base_gold));
                    campaign_dirty = true;
                }
                let cell_events = &world.resource::<crate::kv::DeferredModEvents>().0;
                if cell_events.len() > base_mod_events_len {
                    extra_mod_events.extend_from_slice(&cell_events[base_mod_events_len..]);
                    campaign_dirty = true;
                }
                let cell_mp = world
                    .resource::<crate::world::sim_v7::ModPauseState>()
                    .to_snapshot();
                if cell_mp != base_mod_pause {
                    new_mod_pause = cell_mp;
                    campaign_dirty = true;
                }
                let mut overlay = world.resource_mut::<CampaignOverlay>();
                for intent in overlay.intents.drain(..) {
                    all_intents.push((cid, intent));
                }
                overlay.clear();
            }
        }
        if gold_delta_sum != 0 {
            self.campaign.scripts.gold = base_gold.saturating_add(gold_delta_sum).max(0);
        }
        if !extra_mod_events.is_empty() {
            self.campaign.deferred_mod_events.extend(extra_mod_events);
        }
        self.campaign.mod_pause = new_mod_pause;

        if all_intents.is_empty() && !campaign_dirty {
            return;
        }
        for (_cid, intent) in all_intents {
            match intent {
                CampaignIntent::SetGlobalNumber { name, value } => {
                    crate::script::set_global(&mut self.campaign.scripts.numbers, &name, value);
                }
                CampaignIntent::AddGlobalNumber { name, delta } => {
                    // M13 (Opus review): clamp to NWScript signed-byte global range `-128..=127`!
                    let cur = crate::script::global(&self.campaign.scripts.numbers, &name)
                        .copied()
                        .unwrap_or(0);
                    crate::script::set_global(
                        &mut self.campaign.scripts.numbers,
                        &name,
                        cur.saturating_add(delta)
                            .clamp(i32::from(i8::MIN), i32::from(i8::MAX)),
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
                        let mut q = world.query::<(&Id, Option<&Object>, &mut Fighting)>();
                        for (id, obj, mut fighting) in q.iter_mut(world) {
                            if id.0 == target && fighting.0.alive() {
                                // H1 (Opus review): respect plot immunity and min-1-HP flags!
                                let (plot, min_one_hp) = obj
                                    .and_then(|o| o.facts.as_ref())
                                    .map_or((false, false), |f| {
                                        (f.toughness.plot, f.toughness.min_one_hp)
                                    });
                                if !plot {
                                    let floor_hp = if min_one_hp { 1 } else { 0 };
                                    fighting.0.hp = (fighting.0.hp - damage).max(floor_hp);
                                    fighting.0.last_attacker = Some((attacker, now_ms));
                                    if knockdown_ms > 0 {
                                        fighting.0.knock_down(now_ms, knockdown_ms);
                                    }
                                }
                            }
                        }
                    }
                }
                CampaignIntent::GameComponentWrite {
                    mod_id,
                    component_id,
                    entity,
                    bytes,
                } => {
                    for &cid in cell_ids {
                        if let Some(cell) = self.cells.get_mut(&cid) {
                            let mut tables =
                                cell.sim_mut().world.resource_mut::<ModComponentTables>();
                            if let Some(idx) = tables
                                .descriptors()
                                .iter()
                                .position(|d| d.mod_id == mod_id && d.component_id == component_id)
                            {
                                match &bytes {
                                    Some(raw) => tables.set_slice(idx, entity, raw),
                                    None => tables.remove(idx, entity),
                                }
                            }
                        }
                    }
                }
                CampaignIntent::RequestStartNewModule { module, entry } => {
                    // Canonical `(CellId, seq)` tie-break (`M4-14`): first intent wins!
                    if self.pending_module_transition.is_none() {
                        self.pending_module_transition =
                            Some((module, entry.unwrap_or_else(String::new)));
                    }
                }
                CampaignIntent::AdjustReputation { .. } => {}
            }
        }
        // If a universe `StartNewModule` transition barrier won, cleanly terminate
        // active conversations, trades, and pazaak across ALL active cells (`M4-14`).
        if self.pending_module_transition.is_some() {
            for &cid in cell_ids {
                if let Some(cell) = self.cells.get_mut(&cid) {
                    let world = &mut cell.sim_mut().world;
                    // H3: clear area-lifetime rows (including Classic RTwP `COMP_PARTY`)
                    // on a hard `StartNewModule` transition barrier!
                    world.resource_mut::<ModComponentTables>().drop_area_rows();
                    let mut scripts = world.resource_mut::<Scripts>();
                    scripts.state.talk.conversations.clear();
                    scripts.state.trades.clear();
                    scripts.state.pazaak.clear();
                    world
                        .resource_mut::<sim_world::ConversationHold>()
                        .speakers
                        .clear();
                }
            }
        }
        // Propagate merged campaign script globals & gold back to all active cells.
        for &cid in cell_ids {
            if let Some(cell) = self.cells.get_mut(&cid) {
                cell.apply_campaign(&self.campaign);
            }
        }
    }

    /// Synchronizes `ComponentLifetime::Game` mod component rows AND Classic RTwP's
    /// `rtwp_party` row (`B3` + `H3` / `S5`) deterministically across active cells in
    /// ascending `CellId` order, ONLY when at least one cell's table generation changed
    /// (preserving `SharedSections` byte/digest caches on every quiet tick!).
    fn sync_game_components_step3(&mut self, cell_ids: &[CellId]) {
        // Check whether ANY active cell mutated its mod component tables since last sync!
        let mut changed_cells: Vec<CellId> = Vec::new();
        for &cid in cell_ids {
            if let Some(cell) = self.cells.get(&cid) {
                let tables = cell.sim().world.resource::<ModComponentTables>();
                let cur_gen = (tables.all_peers_generation(), tables.authority_generation());
                if self.last_comp_gens.get(&cid).copied() != Some(cur_gen) {
                    changed_cells.push(cid);
                }
            }
        }
        if changed_cells.is_empty() {
            return;
        }

        // B3: merge row-by-row ONLY from cells whose tables actually mutated this tick
        // (in ascending `CellId` order), so a write in Cell 0 is NEVER overwritten by
        // unchanged rows sitting in Cell 1!
        type MergedSections =
            BTreeMap<(String, String), (sim_core::hooks::ComponentSize, BTreeMap<SimId, Vec<u8>>)>;
        type RtwpPartyRow = (String, String, Vec<(SimId, Vec<u8>)>);
        let mut merged_all: MergedSections = BTreeMap::new();
        let mut merged_auth: MergedSections = BTreeMap::new();
        for sec in self.campaign.game_components_all.as_slice() {
            let entry = merged_all
                .entry((sec.mod_id.clone(), sec.component_id.clone()))
                .or_insert_with(|| (sec.size, BTreeMap::new()));
            for (eid, bytes) in &sec.rows {
                entry.1.insert(*eid, bytes.clone());
            }
        }
        for sec in self.campaign.game_components_authority.as_slice() {
            let entry = merged_auth
                .entry((sec.mod_id.clone(), sec.component_id.clone()))
                .or_insert_with(|| (sec.size, BTreeMap::new()));
            for (eid, bytes) in &sec.rows {
                entry.1.insert(*eid, bytes.clone());
            }
        }

        // Also capture any changed Classic RTwP `rtwp_party` (`Area` lifetime in single-cell,
        // synced across active cells on seamless crossings — `H3`!).
        let mut rtwp_party_row: Option<RtwpPartyRow> = None;

        for &cid in &changed_cells {
            if let Some(cell) = self.cells.get(&cid) {
                let tables = cell.sim().world.resource::<ModComponentTables>();
                let (all_g, auth_g) = tables.to_game_sections();
                for sec in all_g {
                    let entry = merged_all
                        .entry((sec.mod_id, sec.component_id))
                        .or_insert_with(|| (sec.size, BTreeMap::new()));
                    for (eid, bytes) in sec.rows {
                        entry.1.insert(eid, bytes);
                    }
                }
                for sec in auth_g {
                    let entry = merged_auth
                        .entry((sec.mod_id, sec.component_id))
                        .or_insert_with(|| (sec.size, BTreeMap::new()));
                    for (eid, bytes) in sec.rows {
                        entry.1.insert(eid, bytes);
                    }
                }
                for (idx, desc) in tables.descriptors().iter().enumerate() {
                    if desc.component_id == "party" && desc.mod_id.contains("rtwp") {
                        let rows: Vec<(SimId, Vec<u8>)> =
                            tables.table_rows(idx).unwrap_or(&[]).to_vec();
                        if !rows.is_empty() {
                            rtwp_party_row =
                                Some((desc.mod_id.clone(), desc.component_id.clone(), rows));
                        }
                    }
                }
            }
        }

        let to_sections = |map: MergedSections| {
            map.into_iter()
                .map(|((mod_id, component_id), (size, rows))| {
                    sim_world::components::ComponentSection {
                        mod_id,
                        component_id,
                        size,
                        rows: rows.into_iter().collect(),
                    }
                })
                .collect::<Vec<_>>()
        };
        let next_all = to_sections(merged_all);
        let next_auth = to_sections(merged_auth);
        let game_changed = next_all != self.campaign.game_components_all.as_slice()
            || next_auth != self.campaign.game_components_authority.as_slice();

        if game_changed {
            self.campaign.game_components_all =
                sim_world::SharedSections::from_vec(next_all.clone());
            self.campaign.game_components_authority =
                sim_world::SharedSections::from_vec(next_auth.clone());
        }

        for &cid in cell_ids {
            if let Some(cell) = self.cells.get_mut(&cid) {
                let mut tables = cell.sim_mut().world.resource_mut::<ModComponentTables>();
                if game_changed {
                    tables.replace_game_sections(&next_all, &next_auth);
                }
                if let Some((ref mod_id, ref comp_id, ref rows)) = rtwp_party_row
                    && let Some(idx) = tables
                        .descriptors()
                        .iter()
                        .position(|d| &d.mod_id == mod_id && &d.component_id == comp_id)
                {
                    for (eid, raw) in rows {
                        tables.set_slice(idx, *eid, raw);
                    }
                }
                self.last_comp_gens.insert(
                    cid,
                    (tables.all_peers_generation(), tables.authority_generation()),
                );
            }
        }
    }

    /// Cleans up due deferred closures whose `origin_cell` is no longer active (`M1`/`M4-4`),
    /// preventing stale bytecode execution or VM faults when an origin cell unloads.
    fn cleanup_unloaded_origin_closures(&mut self, cell_ids: &[CellId]) {
        let active: BTreeSet<CellId> = cell_ids.iter().copied().collect();
        for &cid in cell_ids {
            if let Some(cell) = self.cells.get_mut(&cid) {
                let mut scripts = cell.sim_mut().world.resource_mut::<Scripts>();
                scripts
                    .state
                    .delayed
                    .retain(|d| active.contains(&d.origin_cell));
                scripts
                    .state
                    .pending
                    .retain(|p| active.contains(&p.origin_cell));
            }
        }
    }

    /// Returns whether `fighter` is in an active close-quarters JA engagement
    /// that must stay pinned to a single cell (`B5` / `S4`).
    fn is_in_active_seam_engagement(fighter: &sim_world::Fighter, now_ms: u64) -> bool {
        fighter.saber.lock.is_some()
            || fighter.grapple.is_some()
            || fighter.force.gripped_by.is_some()
            || fighter.force.channel.is_some()
            || fighter.saber.current_move != sim_world::saber::Move::NONE
            || (fighter.swung_at > 0 && fighter.swung_at.saturating_add(450) > now_ms)
    }

    /// Enforces the **JA Single-Authority Portal Band Rule (`B5` / `S4`)** before Step 2:
    /// any fighter inside an open portal's seam band engaged in close-quarters saber
    /// combat, saber lock, grapple, Force Grip, or within seam-band range of an
    /// opponent in `portal.band_owner()` is migrated into `band_owner()` so all
    /// close-quarters combat resolves inside ONE `CellWorld` in ONE pass.
    fn enforce_single_authority_portal_band(&mut self) -> (Vec<CrossingEntry>, BTreeSet<SimId>) {
        if self.portals.is_empty() || self.cells.len() < 2 {
            return (Vec::new(), BTreeSet::new());
        }
        let now_ms = self.campaign.clock.time_ms;
        let portals = self.portals.clone();
        let mut to_migrate: Vec<CrossingEntry> = Vec::new();
        let mut pinned: BTreeSet<SimId> = BTreeSet::new();

        for portal in &portals {
            if !portal.open {
                continue;
            }
            let owner = portal.band_owner();
            let other = if owner == portal.cell_a {
                portal.cell_b
            } else {
                portal.cell_a
            };
            if !self.cells.contains_key(&owner) || !self.cells.contains_key(&other) {
                continue;
            }
            let Some(other_to_owner) = frame_xform(&self.frames, other, owner) else {
                continue;
            };
            let mut owner_band: Vec<(SimId, [f32; 3], u8)> = Vec::new();
            {
                let world = &mut self.cells.get_mut(&owner).unwrap().sim_mut().world;
                let mut q = world.query::<(&Id, &Player, &Fighting)>();
                for (id, p, f) in q.iter(world) {
                    if f.0.alive() && portal.in_seam_band(owner, p.0.origin) {
                        owner_band.push((id.0, p.0.origin, f.0.faction.unwrap_or(0)));
                        if Self::is_in_active_seam_engagement(&f.0, now_ms) {
                            pinned.insert(id.0);
                        }
                    }
                }
            }
            let owner_level = self.cells[&owner].sim().level().clone();
            let mut candidates: Vec<SimId> = Vec::new();
            let mut lock_pairs: Vec<(SimId, SimId)> = Vec::new();
            {
                let world = &mut self.cells.get_mut(&other).unwrap().sim_mut().world;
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
                let mut q = world.query::<(&Id, &Player, &Fighting)>();
                for (id, p, f) in q.iter(world) {
                    if !f.0.alive()
                        || !portal.in_seam_band(other, p.0.origin)
                        || active_leaps.contains(&id.0.0)
                        || active_links.contains(&id.0.0)
                    {
                        continue;
                    }
                    let fac = f.0.faction.unwrap_or(0);
                    let pos_in_owner = other_to_owner.apply_units(p.0.origin);
                    // H2 (Opus review): verify destination walkmesh/floor exists before pulling!
                    let m = [
                        pos_in_owner[0] * UNIT,
                        pos_in_owner[1] * UNIT,
                        pos_in_owner[2] * UNIT,
                    ];
                    let tr =
                        owner_level.line(None, [m[0], m[1], m[2] + 1.5], [m[0], m[1], m[2] - 4.0]);
                    if tr.start_solid || tr.fraction >= 1.0 {
                        continue;
                    }
                    // H2 (Opus review): use true hostility (Hostile faction = 1 vs PC/ally = 0)
                    // instead of raw `ofac != fac` so neutral/friendly NPCs are never falsely pulled!
                    let near_hostile_in_owner = owner_band.iter().any(|&(_, op, ofac)| {
                        let hostile = (fac == 1 && ofac == 0) || (fac == 0 && ofac == 1);
                        if !hostile {
                            return false;
                        }
                        let dx = pos_in_owner[0] - op[0];
                        let dy = pos_in_owner[1] - op[1];
                        let dz = pos_in_owner[2] - op[2];
                        dx * dx + dy * dy + dz * dz
                            <= portal.band_half_depth_units * portal.band_half_depth_units
                    });
                    if Self::is_in_active_seam_engagement(&f.0, now_ms) || near_hostile_in_owner {
                        candidates.push(id.0);
                        // H2: keep saber-lock and grapple pairs together!
                        if let Some(lock) = &f.0.saber.lock {
                            lock_pairs.push((id.0, lock.enemy));
                        }
                        if let Some(grapple) = &f.0.grapple {
                            lock_pairs.push((id.0, grapple.partner));
                        }
                    }
                }
            }
            for (_, partner) in lock_pairs {
                if self.entity_cells.get(&partner) == Some(&other) && !candidates.contains(&partner)
                {
                    candidates.push(partner);
                }
            }
            candidates.sort();
            for sim_id in candidates {
                if self.rehome_entity(sim_id, other, owner) {
                    pinned.insert(sim_id);
                    to_migrate.push(CrossingEntry {
                        target_cell: owner,
                        source_cell: other,
                        sim_id,
                        portal_id: portal.id,
                    });
                }
            }
        }
        to_migrate.sort();
        (to_migrate, pinned)
    }

    /// Full `rehome(sim_id, src, dst)` contract (`B2`, `H10`, `S2`, `S16`):
    /// migrates ANY entity (Avatar, non-avatar `Object` NPC, `Bolt`, `Placed`, etc.)
    /// along with its `Module::instances` registration, ALL `SimId`-keyed
    /// `CellScriptState` records, rebased `ModNavGoals`, rebased 64-tick `History`,
    /// and non-`Game` `ModComponentTables` rows, leaving 0 orphaned rows in `src`.
    pub fn rehome_entity(&mut self, sim_id: SimId, src_id: CellId, dst_id: CellId) -> bool {
        if src_id == dst_id {
            return false;
        }
        let Some(xform) = frame_xform(&self.frames, src_id, dst_id) else {
            return false;
        };
        if !self.cells.contains_key(&src_id) || !self.cells.contains_key(&dst_id) {
            return false;
        }

        let (
            mut state,
            src_object,
            src_placed,
            src_benched,
            src_away,
            src_wanderer,
            src_motion,
            src_lifetime,
            rehomed_history,
            all_peers_comp,
            authority_comp,
            nav_goal,
            script_bundle,
        ) = {
            let src = self.cells.get_mut(&src_id).unwrap();
            let Some(state) = src.sim_mut().entity_state(sim_id) else {
                return false;
            };
            let src_world = &mut src.sim_mut().world;
            let mut q = src_world.query::<(bevy_ecs::prelude::Entity, &Id)>();
            let Some(ecs_ent) = q
                .iter(src_world)
                .find(|(_, id)| id.0 == sim_id)
                .map(|(e, _)| e)
            else {
                return false;
            };
            let src_object = src_world.get::<Object>(ecs_ent).cloned();
            let src_placed = src_world.get::<Placed>(ecs_ent).map(|p| Placed(p.0));
            let src_benched = src_world.get::<Benched>(ecs_ent).map(|b| Benched(b.0));
            let src_away = src_world.get::<Away>(ecs_ent).is_some();
            let src_wanderer = src_world.get::<crate::world::Wanderer>(ecs_ent).copied();
            let src_motion = src_world.get::<crate::world::Motion>(ecs_ent).copied();
            let src_lifetime = src_world.get::<crate::world::Lifetime>(ecs_ent).copied();
            src_world.despawn(ecs_ent);

            let rehomed_history =
                src_world
                    .resource_mut::<History>()
                    .take_and_rebase(sim_id, xform, f64::from(UNIT));
            let (all_peers_comp, authority_comp) = src_world
                .resource_mut::<ModComponentTables>()
                .take_non_game_entities(|id| id == sim_id);
            let mut nav_goal = src_world
                .resource_mut::<crate::world::sim_v7::ModNavGoals>()
                .0
                .remove(&sim_id.0);
            if let Some(ng) = &mut nav_goal {
                ng.goal.point = xform.apply_units(ng.goal.point);
            }
            src_world
                .resource_mut::<crate::world::sim_v7::ModFacingGoals>()
                .0
                .remove(&sim_id.0);

            let script_bundle = {
                let mut scripts = src_world.resource_mut::<Scripts>();
                let st = &mut scripts.state;
                let locals: Vec<((LocalOwnerKey, u8, i32), i32)> = st
                    .locals
                    .iter()
                    .filter(|((owner, _, _), _)| *owner == LocalOwnerKey::Entity(sim_id.0))
                    .map(|(k, &v)| (k.clone(), v))
                    .collect();
                for (k, _) in &locals {
                    st.locals.remove(k);
                }
                let actions = st.actions.remove(&sim_id.0);
                let uncommandable = st.uncommandable.remove(&sim_id.0);
                let orient_on_click = st.orient_on_click.remove(&sim_id.0);
                let lock_turn = st.lock_turn.remove(&sim_id.0);
                let lock_head = st.lock_head.remove(&sim_id.0);
                let always_update = st.always_update.remove(&sim_id.0);
                let perceived = st.perceived.remove(&sim_id.0);
                let rounds = st.rounds.remove(&sim_id.0);
                let mut applied = Vec::new();
                st.applied.retain(|a| {
                    if a.target.0 == sim_id.0 {
                        applied.push(a.clone());
                        false
                    } else {
                        true
                    }
                });
                let purse = st.purses.remove(&sim_id.0);
                let heartless = st.heartless.remove(&sim_id.0);
                let faction = st.factions.remove(&sim_id.0);
                let perception = st.perception.remove(&sim_id.0);
                let stealth_loss = st.stealth_loss.remove(&sim_id.0);
                let beat = st.beats.remove(&sim_id.0);
                let mut goal = st.goals.remove(&sim_id.0);
                if let Some(g) = &mut goal {
                    g.point = xform.apply_units(g.point);
                }
                let intent = st.intents.remove(&sim_id.0);
                let corpse = st.corpses.remove(&sim_id.0);
                let last: Vec<((u32, u8), u32)> = st
                    .last
                    .iter()
                    .filter(|((k, _), _)| *k == sim_id.0)
                    .map(|(&k, &v)| (k, v))
                    .collect();
                for (k, _) in &last {
                    st.last.remove(k);
                }
                let kept = st.kept.remove(&sim_id.0);
                let swung = st.swung.remove(&sim_id.0);
                let hoard = st.hoards.remove(&sim_id.0);
                let trade = st.trades.remove(&sim_id.0);
                let mut delayed = Vec::new();
                st.delayed.retain(|d| {
                    if d.caller.0 == sim_id.0 {
                        delayed.push(d.clone());
                        false
                    } else {
                        true
                    }
                });
                let mut pending = Vec::new();
                st.pending.retain(|p| {
                    if p.caller.0 == sim_id.0 {
                        pending.push(p.clone());
                        false
                    } else {
                        true
                    }
                });
                (
                    locals,
                    actions,
                    uncommandable,
                    orient_on_click,
                    lock_turn,
                    lock_head,
                    always_update,
                    perceived,
                    rounds,
                    applied,
                    purse,
                    heartless,
                    faction,
                    perception,
                    stealth_loss,
                    beat,
                    goal,
                    intent,
                    corpse,
                    last,
                    kept,
                    swung,
                    hoard,
                    trade,
                    delayed,
                    pending,
                )
            };

            (
                state,
                src_object,
                src_placed,
                src_benched,
                src_away,
                src_wanderer,
                src_motion,
                src_lifetime,
                rehomed_history,
                all_peers_comp,
                authority_comp,
                nav_goal,
                script_bundle,
            )
        };

        state.position = xform.apply_metres(state.position, f64::from(UNIT));
        if let Some(p) = &mut state.player {
            p.origin = xform.apply_units(p.origin);
            p.takeoff_z = xform.apply_z_units(p.takeoff_z);
            if matches!(p.ground, Some(sim_world::motion::Ground::Entity(_))) {
                p.ground = None;
            }
        }
        if let Some(m) = &mut state.missile {
            m.base = xform.apply_units(m.base);
        }

        let dst = self.cells.get_mut(&dst_id).unwrap();
        let dst_world = &mut dst.sim_mut().world;
        // Never bump `dst_world`'s `NextId` to `state.id.0 + 1`: each cell allocates
        // strictly from its own disjoint leased `IdLeaseBlock` (`B3`), so jumping
        // `NextId` to an arriving entity's birth-cell ID would collide with that cell!

        let reindexed_object = src_object.map(|mut obj| {
            let tpl = obj
                .facts
                .as_ref()
                .map(|f| f.template.clone())
                .unwrap_or_else(String::new);
            let yaw = state
                .player
                .map(|p| p.view[1])
                .or_else(|| obj.facts.as_ref().map(|f| f.yaw))
                .unwrap_or(0.0);
            let new_idx = dst_world
                .resource_mut::<crate::world::Module>()
                .instances
                .insert_rehomed(obj.kind, tpl, yaw, obj.facts.clone());
            obj.index = new_idx;
            obj
        });

        let mut spawned = dst_world.spawn(Id(state.id));
        if let Kind::Avatar(seat) = state.kind {
            spawned.insert(Avatar(seat));
        }
        if let Some(obj) = reindexed_object {
            spawned.insert(obj);
        }
        if let Some(mut placed) = src_placed {
            placed.0 = xform.apply_metres(placed.0, f64::from(UNIT));
            spawned.insert(placed);
        }
        if let Some(benched) = src_benched {
            spawned.insert(benched);
        }
        if src_away {
            spawned.insert(Away);
        }
        if let Some(w) = src_wanderer {
            spawned.insert(w);
        }
        if let Some(mut m) = src_motion {
            m.position = xform.apply_metres(m.position, f64::from(UNIT));
            spawned.insert(m);
        }
        if let Some(l) = src_lifetime {
            spawned.insert(l);
        }
        if let Some(player) = state.player {
            spawned.insert(Player(player));
        }
        if let Some(fighter) = state.fighter {
            spawned.insert(Fighting(fighter));
        }
        if let Some(sheet) = state.sheet {
            spawned.insert(sim_world::PlayerSheet(sheet));
        }
        if let Some(missile) = state.missile {
            spawned.insert(Bolt(missile));
        }
        if let Some(hist) = rehomed_history {
            dst_world
                .resource_mut::<History>()
                .insert_rehomed(sim_id, hist);
        }
        if let Some(ng) = nav_goal {
            dst_world
                .resource_mut::<crate::world::sim_v7::ModNavGoals>()
                .0
                .insert(sim_id.0, ng);
        }
        {
            let mut tables = dst_world.resource_mut::<ModComponentTables>();
            tables.insert_sections(&all_peers_comp, ComponentSync::AllPeers);
            tables.insert_sections(&authority_comp, ComponentSync::AuthorityOnly);
        }
        {
            let (
                locals,
                actions,
                uncommandable,
                orient_on_click,
                lock_turn,
                lock_head,
                always_update,
                perceived,
                rounds,
                applied,
                purse,
                heartless,
                faction,
                perception,
                stealth_loss,
                beat,
                goal,
                intent,
                corpse,
                last,
                kept,
                swung,
                hoard,
                trade,
                delayed,
                pending,
            ) = script_bundle;
            let mut scripts = dst_world.resource_mut::<Scripts>();
            let st = &mut scripts.state;
            for (k, v) in locals {
                st.locals.insert(k, v);
            }
            if let Some(v) = actions {
                st.actions.insert(sim_id.0, v);
            }
            if uncommandable {
                st.uncommandable.insert(sim_id.0);
            }
            if let Some(v) = orient_on_click {
                st.orient_on_click.insert(sim_id.0, v);
            }
            if lock_turn {
                st.lock_turn.insert(sim_id.0);
            }
            if lock_head {
                st.lock_head.insert(sim_id.0);
            }
            if always_update {
                st.always_update.insert(sim_id.0);
            }
            if let Some(v) = perceived {
                st.perceived.insert(sim_id.0, v);
            }
            if let Some(v) = rounds {
                st.rounds.insert(sim_id.0, v);
            }
            st.applied.extend(applied);
            if let Some(v) = purse {
                st.purses.insert(sim_id.0, v);
            }
            if heartless {
                st.heartless.insert(sim_id.0);
            }
            if let Some(v) = faction {
                st.factions.insert(sim_id.0, v);
            }
            if let Some(v) = perception {
                st.perception.insert(sim_id.0, v);
            }
            if let Some(v) = stealth_loss {
                st.stealth_loss.insert(sim_id.0, v);
            }
            if let Some(v) = beat {
                st.beats.insert(sim_id.0, v);
            }
            if let Some(v) = goal {
                st.goals.insert(sim_id.0, v);
            }
            if let Some(v) = intent {
                st.intents.insert(sim_id.0, v);
            }
            if let Some(v) = corpse {
                st.corpses.insert(sim_id.0, v);
            }
            for (k, v) in last {
                st.last.insert(k, v);
            }
            if kept {
                st.kept.insert(sim_id.0);
            }
            if let Some(v) = swung {
                st.swung.insert(sim_id.0, v);
            }
            if let Some(v) = hoard {
                st.hoards.insert(sim_id.0, v);
            }
            if let Some(v) = trade {
                st.trades.insert(sim_id.0, v);
            }
            st.delayed.extend(delayed);
            st.pending.extend(pending);
        }

        self.entity_cells.insert(sim_id, dst_id);
        if let Kind::Avatar(seat) = state.kind {
            self.seat_cells.insert(seat, dst_id);
        }
        true
    }

    /// Detects Avatars, mobile NPCs (`Player`), & Bolts crossing open `PortalSpec`
    /// boundaries and migrates them deterministically in sorted
    /// `(target_cell, source_cell, sim_id)` order (`S2`, `S3`, `S10`, `B5`).
    fn collect_and_apply_crossings(&mut self, band_pinned: &BTreeSet<SimId>) -> Vec<CrossingEntry> {
        if self.portals.is_empty() || self.cells.len() < 2 {
            return Vec::new();
        }
        let mut crossings: Vec<CrossingEntry> = Vec::new();
        let active_set: BTreeSet<CellId> = self.cells.keys().copied().collect();

        for (&src_cell, cell) in &mut self.cells {
            let world = &mut cell.sim_mut().world;
            let now_ms = world.resource::<Clock>().time_ms;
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

            let mut q = world.query::<(&Id, Option<&Player>, Option<&Fighting>, Option<&Bolt>)>();
            for (id, player, fighting, bolt) in q.iter(world) {
                if band_pinned.contains(&id.0) {
                    continue;
                }
                let pos_units = if let Some(p) = player {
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
                        if src_cell == portal.band_owner()
                            && fighting
                                .is_some_and(|f| Self::is_in_active_seam_engagement(&f.0, now_ms))
                        {
                            break;
                        }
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

        crossings.sort();

        let cur_tick = self.campaign.clock.tick;
        let mut applied = Vec::with_capacity(crossings.len());
        for entry in crossings {
            // M7 (Opus review): 4-tick per-entity crossing cooldown prevents bounce-back!
            if self
                .crossing_cooldown
                .get(&entry.sim_id)
                .is_some_and(|&until| cur_tick < until)
            {
                continue;
            }
            if self.rehome_entity(entry.sim_id, entry.source_cell, entry.target_cell) {
                self.crossing_cooldown
                    .insert(entry.sim_id, cur_tick.saturating_add(4));
                applied.push(entry);
            }
        }
        applied
    }

    fn compute_universe_hash(&self, snapshots: &BTreeMap<CellId, Snapshot>) -> SnapshotHash {
        let mut hasher = blake3::Hasher::new();
        hasher.update(b"kjk-universe-hash-v2\0");
        hasher.update(&self.campaign.clock.tick.to_le_bytes());
        hasher.update(&self.campaign.clock.time_ms.to_le_bytes());
        hasher.update(&self.campaign.scripts.gold.to_le_bytes());
        hasher.update(&u8::from(self.campaign.paused_by.is_some()).to_le_bytes());
        // M12 (Opus review): fold stash digest, ID allocator watermarks, and active frames
        // into the universe hash so co-op peers detect any stash/lease/frame divergence immediately!
        hasher.update(&self.stashed_cells.universe_digest());
        hasher.update(&self.id_allocator.highest_leased_entity_id().to_le_bytes());
        hasher.update(&self.id_allocator.next_item_id().to_le_bytes());
        hasher.update(&self.id_allocator.next_effect_id().to_le_bytes());
        hasher.update(&self.id_allocator.next_deferred_order().to_le_bytes());
        hasher.update(&(self.frames.len() as u32).to_le_bytes());
        for (&cid, frame) in &self.frames {
            hasher.update(&cid.0.to_le_bytes());
            for axis in frame.origin_units_256 {
                hasher.update(&axis.to_le_bytes());
            }
        }
        hasher.update(&(snapshots.len() as u32).to_le_bytes());
        for (&cid, snap) in snapshots {
            hasher.update(&cid.0.to_le_bytes());
            hasher.update(&snap.hash().0);
        }
        SnapshotHash(*hasher.finalize().as_bytes())
    }
}
