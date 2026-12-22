//! Per-cell simulation world (`PR 4.0a`).
//!
//! Each active cell in a single-cell or multi-cell universe owns its own
//! independent [`CellWorld`] (its own `bevy_ecs::World`, `Schedule`, spatial
//! collision `Level`, `Entity`+`Area` mod components, and `CellScriptState`).
//!
//! Universe-global state lives in [`crate::CampaignState`] and is synchronized
//! cleanly at tick boundaries without cross-cell shared mutable locks.

use std::sync::Arc;

use bevy_ecs::prelude::World;
use sim_core::{CellId, CellIds, DecodeError, SimId, SimRng};
use sim_world::Streams;

use crate::campaign::CampaignState;
use crate::components::ModComponentTables;
use crate::input::{Seat, TickInput};
use crate::install::InstallError;
use crate::notice::Notice;
use crate::script::{CampaignScriptState, CellScriptState, State};
use crate::snapshot::{EntityState, Snapshot};
use crate::wire::{Reader, Writer};
use crate::world::{Level, RewindPoint, SimWorld, StepReason, WorldConfig};

/// Where a cell gets its random numbers and its ids from. What a stash, a save
/// or a checkpoint keeps of a cell has them beside its snapshot, because the
/// snapshot has neither the runs of ids nor the streams the cell started with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CellSources {
    pub shared: SimRng,
    pub authority: SimRng,
    pub ids: CellIds,
}

impl CellSources {
    pub(crate) fn encode(&self, out: &mut Writer) {
        self.shared.encode(out);
        self.authority.encode(out);
        self.ids.encode(out);
    }

    pub(crate) fn decode(input: &mut Reader<'_>) -> Result<Self, DecodeError> {
        Ok(Self {
            shared: SimRng::decode(input)?,
            authority: SimRng::decode(input)?,
            ids: CellIds::decode(input)?,
        })
    }
}

/// One self-contained simulated cell owned by [`crate::SimWorld`] or
/// (in PR 4.1a+) a multi-cell `Universe`.
pub struct CellWorld {
    cell_id: CellId,
    sim: SimWorld,
    /// Its last snapshot, as long as nothing has changed the cell since.
    as_is: Option<Arc<Snapshot>>,
}

impl CellWorld {
    fn with(cell_id: CellId, sim: SimWorld) -> Self {
        let as_is = None;
        Self {
            cell_id,
            sim,
            as_is,
        }
    }

    /// Creates a new [`CellWorld`] with identity `cell_id`.
    pub fn new(cell_id: CellId, config: WorldConfig, level: Level) -> Result<Self, InstallError> {
        Self::new_with_rules(
            cell_id,
            config,
            level,
            Arc::new(rules::RuleBook::defaults()),
        )
    }

    /// Creates a new [`CellWorld`] with custom [`rules::RuleBook`].
    pub fn new_with_rules(
        cell_id: CellId,
        config: WorldConfig,
        level: Level,
        rules: Arc<rules::RuleBook>,
    ) -> Result<Self, InstallError> {
        let mut sim = SimWorld::new_with_rules(config, level, rules)?;
        sim.starts_as(cell_id);
        Ok(Self::with(cell_id, sim))
    }

    /// Restores a [`CellWorld`] from a [`Snapshot`] and [`Level`].
    pub fn from_snapshot(
        cell_id: CellId,
        snapshot: &Snapshot,
        level: Level,
    ) -> Result<Self, InstallError> {
        let sim = SimWorld::from_snapshot(snapshot, level)?;
        Ok(Self::from_sim(cell_id, sim))
    }

    /// Restores a cell of a universe from what a stash, a save or a checkpoint
    /// kept of it: its snapshot, its scripts and its sources. The scripts'
    /// campaign half is the universe's.
    pub(crate) fn restore(
        cell_id: CellId,
        (snapshot, scripts): (&Snapshot, CellScriptState),
        sources: &CellSources,
        campaign: CampaignScriptState,
        level: Level,
        rules: Arc<rules::RuleBook>,
    ) -> Result<Self, InstallError> {
        let mut sim = SimWorld::from_snapshot_with_rules(snapshot, level, rules)?;
        sim.set_cell_id(cell_id);
        {
            let mut streams = sim.world.resource_mut::<Streams>();
            (streams.shared, streams.authority) = (sources.shared, sources.authority);
        }
        sim.set_script_state(State::join_campaign_cell(campaign, scripts));
        sim.set_cell_ids(sources.ids);
        Ok(Self::with(cell_id, sim))
    }

    /// This cell's random streams and counters as they are now.
    pub fn sources(&self) -> CellSources {
        let streams = self.sim.world.resource::<Streams>();
        CellSources {
            shared: streams.shared,
            authority: streams.authority,
            ids: self.sim.cell_ids(),
        }
    }

    /// Wraps an existing [`SimWorld`] as a [`CellWorld`] with the given `cell_id`.
    pub fn from_sim(cell_id: CellId, mut sim: SimWorld) -> Self {
        sim.set_cell_id(cell_id);
        Self::with(cell_id, sim)
    }

    /// Unwraps the inner [`SimWorld`].
    pub fn into_sim(self) -> SimWorld {
        self.sim
    }

    /// This cell's stable [`CellId`].
    pub fn cell_id(&self) -> CellId {
        self.cell_id
    }

    /// Borrows the inner [`SimWorld`].
    pub fn sim(&self) -> &SimWorld {
        &self.sim
    }

    /// Mutably borrows the inner [`SimWorld`], to change it.
    pub fn sim_mut(&mut self) -> &mut SimWorld {
        self.as_is = None;
        &mut self.sim
    }

    /// The world, to read it with a query, or to change what no snapshot has.
    pub(crate) fn peek(&mut self) -> &mut World {
        &mut self.sim.world
    }

    /// The entity `id` as it is now, if it is in this cell.
    pub(crate) fn entity(&mut self, id: SimId) -> Option<EntityState> {
        self.sim.entity_state(id)
    }

    /// Whether something changed this cell since its last snapshot.
    pub(crate) fn changed(&self) -> bool {
        self.as_is.is_none()
    }

    /// Extracts the universe-global [`CampaignState`] from this cell.
    pub fn extract_campaign(&self) -> CampaignState {
        CampaignState::extract_from_world(&self.sim.world)
    }

    /// Applies universe-global [`CampaignState`] onto this cell without
    /// disturbing cell-local entities, `Area`/`Entity` mod components, or
    /// `CellScriptState`.
    pub fn apply_campaign(&mut self, campaign: &CampaignState) {
        campaign.apply_to_world(&mut self.sim_mut().world);
    }

    /// Splits this cell's script state into `(CampaignScriptState, CellScriptState)`.
    pub fn split_script_state(&self) -> (CampaignScriptState, CellScriptState) {
        self.sim.script_state().clone().split_campaign_cell()
    }

    /// Drops `ComponentLifetime::Area` rows belonging ONLY to this cell, leaving
    /// `ComponentLifetime::Game` and `ComponentLifetime::Entity` rows intact.
    pub fn drop_area_components(&mut self) {
        (self.sim_mut().world.resource_mut::<ModComponentTables>()).drop_area_rows();
    }

    /// Steps this cell by one tick and returns its [`Snapshot`].
    pub fn step(
        &mut self,
        tick: u64,
        input: &TickInput,
        msec: u32,
        reason: StepReason,
    ) -> Snapshot {
        crate::step(self.sim_mut(), tick, input, msec, reason)
    }

    /// Takes a [`Snapshot`] of this cell.
    pub fn snapshot(&mut self) -> Snapshot {
        self.sim.snapshot()
    }

    /// This cell's [`Snapshot`], taken again only when something changed the
    /// cell since the last one.
    pub fn shared_snapshot(&mut self) -> Arc<Snapshot> {
        let sim = &mut self.sim;
        Arc::clone(self.as_is.get_or_insert_with(|| Arc::new(sim.snapshot())))
    }

    /// Takes what this cell's players were told since the last call. No snapshot
    /// has the notices, so the last one still fits the cell.
    pub fn take_notices(&mut self) -> Vec<(Seat, Notice)> {
        self.sim.take_notices()
    }

    /// This cell as it is now, before its next tick, `tick`.
    pub fn rewind_point(&mut self, tick: u64) -> RewindPoint {
        let snapshot = self.shared_snapshot();
        self.sim.rewind_point(tick, snapshot)
    }

    /// Takes this cell's last tick back. It is again as it was at `point`, right
    /// before that tick, but with the campaign `now`. Its campaign at `point`
    /// was `had`.
    pub fn rewind(&mut self, point: RewindPoint, had: &CampaignState, now: &CampaignState) {
        self.put_back(point, had);
        self.go_on_with(now);
    }

    /// The first half of [`Self::rewind`], which takes nearly all of its time.
    pub(crate) fn put_back(&mut self, point: RewindPoint, had: &CampaignState) {
        self.sim_mut().put_back(point, &had.scripts);
    }

    /// The second half of [`Self::rewind`].
    pub(crate) fn go_on_with(&mut self, now: &CampaignState) {
        self.sim_mut().go_on_with(now);
    }
}
