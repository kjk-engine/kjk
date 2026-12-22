//! Per-cell simulation world (`PR 4.0a`).
//!
//! Each active cell in a single-cell or multi-cell universe owns its own
//! independent [`CellWorld`] (its own `bevy_ecs::World`, `Schedule`, spatial
//! collision `Level`, `Entity`+`Area` mod components, and `CellScriptState`).
//!
//! Universe-global state lives in [`crate::CampaignState`] and is synchronized
//! cleanly at tick boundaries without cross-cell shared mutable locks.

use std::sync::Arc;

use sim_core::{CellId, SimRng};
use sim_world::Streams;

use crate::campaign::CampaignState;
use crate::components::ModComponentTables;
use crate::input::TickInput;
use crate::install::InstallError;
use crate::script::{CampaignScriptState, CellScriptState, State};
use crate::snapshot::Snapshot;
use crate::world::{Level, SimWorld, StepReason, WorldConfig};

/// One self-contained simulated cell owned by [`crate::SimWorld`] or
/// (in PR 4.1a+) a multi-cell `Universe`.
pub struct CellWorld {
    cell_id: CellId,
    sim: SimWorld,
}

impl CellWorld {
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
        Ok(Self { cell_id, sim })
    }

    /// Restores a [`CellWorld`] from a [`Snapshot`] and [`Level`].
    pub fn from_snapshot(
        cell_id: CellId,
        snapshot: &Snapshot,
        level: Level,
    ) -> Result<Self, InstallError> {
        let mut sim = SimWorld::from_snapshot(snapshot, level)?;
        sim.set_cell_id(cell_id);
        Ok(Self { cell_id, sim })
    }

    /// Restores a cell of a universe from what a stash, a save or a checkpoint
    /// kept of it: its snapshot, its scripts and its `(shared, authority)`
    /// random streams. The scripts' campaign half is the universe's.
    pub(crate) fn restore(
        cell_id: CellId,
        (snapshot, scripts): (&Snapshot, CellScriptState),
        (shared, authority): (SimRng, SimRng),
        campaign: CampaignScriptState,
        level: Level,
        rules: Arc<rules::RuleBook>,
    ) -> Result<Self, InstallError> {
        let mut sim = SimWorld::from_snapshot_with_rules(snapshot, level, rules)?;
        sim.set_cell_id(cell_id);
        {
            let mut streams = sim.world.resource_mut::<Streams>();
            (streams.shared, streams.authority) = (shared, authority);
        }
        sim.set_script_state(State::join_campaign_cell(campaign, scripts));
        Ok(Self { cell_id, sim })
    }

    /// Wraps an existing [`SimWorld`] as a [`CellWorld`] with the given `cell_id`.
    pub fn from_sim(cell_id: CellId, mut sim: SimWorld) -> Self {
        sim.set_cell_id(cell_id);
        Self { cell_id, sim }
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

    /// Mutably borrows the inner [`SimWorld`].
    pub fn sim_mut(&mut self) -> &mut SimWorld {
        &mut self.sim
    }

    /// Extracts the universe-global [`CampaignState`] from this cell.
    pub fn extract_campaign(&self) -> CampaignState {
        CampaignState::extract_from_world(&self.sim.world)
    }

    /// Applies universe-global [`CampaignState`] onto this cell without
    /// disturbing cell-local entities, `Area`/`Entity` mod components, or
    /// `CellScriptState`.
    pub fn apply_campaign(&mut self, campaign: &CampaignState) {
        campaign.apply_to_world(&mut self.sim.world);
    }

    /// Splits this cell's script state into `(CampaignScriptState, CellScriptState)`.
    pub fn split_script_state(&self) -> (CampaignScriptState, CellScriptState) {
        self.sim.script_state().clone().split_campaign_cell()
    }

    /// Drops `ComponentLifetime::Area` rows belonging ONLY to this cell, leaving
    /// `ComponentLifetime::Game` and `ComponentLifetime::Entity` rows intact.
    pub fn drop_area_components(&mut self) {
        self.sim
            .world
            .resource_mut::<ModComponentTables>()
            .drop_area_rows();
    }

    /// Steps this cell by one tick and returns its [`Snapshot`].
    pub fn step(
        &mut self,
        tick: u64,
        input: &TickInput,
        msec: u32,
        reason: StepReason,
    ) -> Snapshot {
        crate::step(&mut self.sim, tick, input, msec, reason)
    }

    /// Takes a [`Snapshot`] of this cell.
    pub fn snapshot(&mut self) -> Snapshot {
        self.sim.snapshot()
    }
}
