//! Per-cell simulation world (`PR 4.0a`).
//!
//! Each active cell in a single-cell or multi-cell universe owns its own
//! independent [`CellWorld`] (its own `bevy_ecs::World`, `Schedule`, spatial
//! collision `Level`, `Entity`+`Area` mod components, and `CellScriptState`).
//!
//! Universe-global state lives in [`crate::CampaignState`] and is synchronized
//! cleanly at tick boundaries without cross-cell shared mutable locks.

use std::collections::BTreeSet;
use std::sync::Arc;

use bevy_ecs::prelude::World;
use bevy_ecs::query::Allow;
use sim_core::tables::Tables;
use sim_core::{CellId, CellIds, DecodeError, SimId, SimRng};
use sim_world::craft::CraftBody;
use sim_world::{Away, Clock, Id, Streams};

use crate::campaign::CampaignState;
use crate::components::ModComponentTables;
use crate::input::{Seat, TickInput};
use crate::install::InstallError;
use crate::kept::KeepsQueries as _;
use crate::notice::Notice;
use crate::script::{CampaignScriptState, CellScriptState, State};
use crate::snapshot::{EntityState, Snapshot, Stash};
use crate::universe_crossing::forget_the_dead;
use crate::visitors::Visitors;
use crate::wire::{Reader, Versions, Writer};
use crate::world::scripts::Scripts;
use crate::world::{Level, Module, RewindPoint, SimWorld, StepReason, WorldConfig};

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

/// What a stash, a save or a checkpoint keeps of a cell beside its
/// [`CellSources`].
#[derive(Debug, Clone)]
pub struct CellState {
    /// Without the modules that the party left, because they are the campaign's.
    pub snapshot: Snapshot,
    pub scripts: CellScriptState,
    /// The snapshot only has the names of their templates.
    pub visitors: Visitors,
}

impl CellState {
    /// The bytes of the snapshot, and those of the scripts with the visitors
    /// after them.
    pub(crate) fn encode(&self) -> [Vec<u8>; 2] {
        let campaign = CampaignScriptState::default();
        let scripts = State::join_campaign_cell(campaign, self.scripts.clone());
        let mut out = Writer::default();
        scripts.encode(&mut out);
        out.bytes(&self.visitors.encode());
        [self.snapshot.encode(), out.0]
    }

    /// Reads what [`Self::encode`] of a build with the formats `versions` wrote.
    pub(crate) fn decode(
        [snapshot, scripts]: [&[u8]; 2],
        versions: Versions,
    ) -> Result<Self, DecodeError> {
        let mut found = versions;
        let snapshot = Snapshot::decode_stored(snapshot, &mut found)?;
        let mut input = Reader::new("cell scripts", scripts).with_versions(versions);
        if found != versions {
            return Err(input.invalid("format of the snapshot", 0));
        }
        let (_, scripts) = State::decode(&mut input)?.split_campaign_cell();
        Ok(Self {
            snapshot,
            scripts,
            visitors: Visitors::decode_as(input.rest(), versions)?,
        })
    }
}

/// So many ticks are between two calls of [`CellWorld::forget_the_past`]. It is ten seconds.
pub(crate) const FORGETS_EVERY: u64 = 1_250;

/// A cell of a universe keeps so many lines of each list of what its scripts reported.
const KEPT_LINES: usize = 1_000;

/// One self-contained simulated cell owned by [`crate::SimWorld`] or
/// (in PR 4.1a+) a multi-cell `Universe`.
pub struct CellWorld {
    cell_id: CellId,
    /// It is large, and a cell goes from thread to thread in each tick (`CellPool`).
    sim: Box<SimWorld>,
    /// Its last snapshot, as long as nothing has changed the cell since.
    as_is: Option<Arc<Snapshot>>,
    /// The memory of the entities of an older snapshot, for the next one.
    spare: Vec<EntityState>,
    /// The cell as it was before the last tick of its universe, when it can have to do that tick
    /// again. It stays until the next tick, so that the thread which steps the cell frees it.
    before: Option<Box<RewindPoint>>,
}

impl CellWorld {
    fn with(cell_id: CellId, sim: SimWorld) -> Self {
        Self {
            cell_id,
            sim: Box::new(sim),
            as_is: None,
            spare: Vec::new(),
            before: None,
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
    /// kept of it. The scripts' campaign half is the universe's.
    pub(crate) fn restore(
        cell_id: CellId,
        state: CellState,
        sources: &CellSources,
        campaign: CampaignScriptState,
        level: Level,
        rules: Arc<rules::RuleBook>,
    ) -> Result<Self, InstallError> {
        let CellState {
            snapshot,
            scripts,
            visitors,
        } = state;
        let mut sim = SimWorld::from_snapshot_with_visitors(&snapshot, &visitors, level, rules)?;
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

    /// What a stash, a save or a checkpoint keeps of this cell. The campaign tables of mods can
    /// be large, and they are the same for all cells, so the universe keeps them.
    pub fn state(&mut self) -> CellState {
        let mut snapshot = (*self.shared_snapshot()).clone();
        snapshot.stash = Stash::default();
        snapshot.mod_data.tables = Tables::default();
        CellState {
            snapshot,
            scripts: self.split_script_state().1,
            visitors: self.visitors(),
        }
    }

    /// Those in this cell who came from another cell, and who left it for one.
    /// Whoever sends this cell's snapshot has to send them too
    /// ([`Visitors::encode`]), because no level but that of their first cell has
    /// their templates.
    pub fn visitors(&self) -> Visitors {
        self.sim.world.resource::<Module>().instances.visitors()
    }

    /// Frees the numbers of the visitors who died or were destroyed. It is the
    /// first thing in each step of the cell, so every machine does it at the
    /// same time.
    pub(crate) fn free_the_gone(&mut self) {
        if !(self.sim.world.resource::<Module>().instances).has_visitors() {
            return;
        }
        let world = &mut self.sim.world;
        let mut all = world.kept_filtered::<&Id, Allow<Away>>();
        let living = all.iter(world).map(|id| id.0).collect();
        let instances = &mut self.sim_mut().world.resource_mut::<Module>().instances;
        instances.free_others(&living);
    }

    /// Forgets the dead whose bodies are gone, the times of old hits, and all but the newest lines
    /// of what the scripts reported. A universe can run for weeks, and all of it would grow for as
    /// long as the cell is active.
    pub(crate) fn forget_the_past(&mut self) {
        let every_ms = self.sim.rules().world.timings.damaged_every_ms;
        let world = &mut self.sim_mut().world;
        let now_ms = world.resource::<Clock>().time_ms;
        let mut all = world.kept_filtered::<&Id, Allow<Away>>();
        let here: BTreeSet<u32> = all.iter(world).map(|id| id.0.0).collect();
        let mut scripts = world.resource_mut::<Scripts>();
        let Scripts { state, report, .. } = &mut *scripts;
        forget_the_dead(state, &here);
        // An older time does not hold back the next event, just as if there were none.
        for times in [&mut state.watch.attacked, &mut state.watch.spelled] {
            times.retain(|_, at| now_ms < *at + every_ms);
        }
        report.keep_newest(KEPT_LINES);
    }

    /// Wraps an existing [`SimWorld`] as a [`CellWorld`] with the given `cell_id`.
    pub fn from_sim(cell_id: CellId, mut sim: SimWorld) -> Self {
        sim.set_cell_id(cell_id);
        Self::with(cell_id, sim)
    }

    /// Unwraps the inner [`SimWorld`].
    pub fn into_sim(self) -> SimWorld {
        *self.sim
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
        // Nobody else has this snapshot, so its memory is free.
        if let Some(mut last) = self.as_is.take()
            && let Some(last) = Arc::get_mut(&mut last)
        {
            self.spare = std::mem::take(&mut last.entities);
        }
        &mut self.sim
    }

    /// The world, to read it with a query, or to change what no snapshot has.
    pub(crate) fn peek(&mut self) -> &mut World {
        &mut self.sim.world
    }

    /// The level has the star systems around the ships in this cell from now on. No snapshot has
    /// the star systems, so the last one stays right.
    pub(crate) fn follow_charts(&mut self) {
        self.sim.follow_charts();
    }

    /// The level has the star systems `stars` from now on.
    pub(crate) fn set_stars(&mut self, stars: Arc<space_api::UniverseCatalog>) {
        self.sim.set_stars(stars);
    }

    /// The entity `id` as it is now, if it is in this cell.
    pub fn entity(&mut self, id: SimId) -> Option<EntityState> {
        self.sim.entity_state(id)
    }

    /// The body of the craft `id`.
    pub(crate) fn craft_body(&mut self, id: SimId) -> Option<CraftBody> {
        self.sim.craft_body(id)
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
        self.free_the_gone();
        crate::step(self.sim_mut(), tick, input, msec, reason)
    }

    /// Takes a [`Snapshot`] of this cell.
    pub fn snapshot(&mut self) -> Snapshot {
        self.sim.snapshot()
    }

    /// This cell's [`Snapshot`], taken again only when something changed the
    /// cell since the last one.
    pub fn shared_snapshot(&mut self) -> Arc<Snapshot> {
        let (sim, spare) = (&mut self.sim, &mut self.spare);
        Arc::clone(
            (self.as_is).get_or_insert_with(|| Arc::new(sim.snapshot_in(std::mem::take(spare)))),
        )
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

    /// Notes how the cell is before the tick `tick`, for [`Self::go_back`]. With none it will not
    /// have to do the tick again.
    pub(crate) fn note_before(&mut self, tick: Option<u64>) {
        self.before = None;
        self.before = tick.map(|tick| Box::new(self.rewind_point(tick)));
    }

    /// Whether [`Self::go_back`] can take the last tick back.
    pub(crate) fn can_go_back(&self) -> bool {
        self.before.is_some()
    }

    /// Takes the last tick back ([`Self::put_back`]), if the cell noted how it was before it.
    pub(crate) fn go_back(&mut self, had: &CampaignState) {
        if let Some(point) = self.before.take() {
            self.put_back(*point, had);
        }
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
