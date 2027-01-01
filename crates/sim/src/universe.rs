//! Multi-cell `Universe` coordinator (`PR 4.1a` + `PR 4.1b` foundations).
//!
//! Coordinates 1 to `MAX_ACTIVE_CELLS` simultaneously active [`CellWorld`]s
//! around a single authoritative [`CampaignState`], exact Seam 2 [`CellFrame`]s,
//! deterministic block ID leasing (`CampaignIdAllocator`), Step 1 universe clock /
//! pause / world-freeze / defeat authority, persisted per-cell RNG streams, and
//! deterministic Step 4 entity crossings sorted by `(target_cell, source_cell, sim_id)`.
//! The cells step side by side on a few threads (`CellPool`).
//!
//! In `UniverseMode::SingleCell` (default), `Universe::step` bypasses all multi-cell
//! overhead and delegates directly to the active cell.

use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, OnceLock};

use bevy_ecs::prelude::{Has, With, Without};
use bevy_ecs::query::Allow;
use collision::UNIT;
use sim_core::campaign::{ModRequest, Owner, Request};
use sim_core::cold_cx::DeferredModEvent;
use sim_core::craft::CraftRequest;
use sim_core::hooks::ComponentLifetime;
use sim_core::universe::{
    CellFrame, CrossingEntry, FrameMotion, MOST_FRAMES_ABOVE, ModuleTransition, Portal, PortalSpec,
    RigidXform, TimeRule, TransitionRule, UniverseMode, derive_cell_rng_streams, frame_and_parents,
    frame_xform,
};
use sim_core::{
    CampaignIdAllocator, CellId, CellIds, IdKind, IdMarks, IdShare, OutOfLimits, PartInstanceId,
    SimId, SimRng, SnapshotHash,
};
use sim_world::craft::{Attached, CellPhysics, CraftBody, CraftState, CraftSystems, FittedPart};
use sim_world::location::Location;
use sim_world::party::PartyState;
use sim_world::universe_views::{
    ActiveEntityEntry, CampaignIntent, CampaignOverlay, PartyFacts, PortalNeighbor,
    PortalNeighborView, SeamEntityPose, UniversePartyView,
};
use sim_world::world::{sheet_of, side_of};
use sim_world::{
    Avatar, Away, Benched, Bolt, Clock, CombatLevel, Fighting, Id, ModKvStore, NextId, Object,
    Placed, Player, PlayerSheet, RuleBookRes, SharedSections, Streams,
};

use crate::action::{Action, ActionRoute, HostOrder, TravelOrder};
use crate::anchor::{self, Moving};
use crate::campaign::CampaignState;
use crate::campaign_merge::{self, Changes, Taken};
use crate::cell_index::{self, CellIndex};
use crate::cell_pool::CellPool;
use crate::cell_world::{CellWorld, FORGETS_EVERY};
use crate::combat::damage::{Assessed, Blow, Member, PreResolved, Relation, Source, apply};
use crate::combat::effects::sheet_now_with_rules;
use crate::combat::fighter::Outcome;
use crate::combat::sheet::flags;
use crate::components::ModComponentTables;
use crate::input::{Seat, TickInput};
use crate::install::InstallError;
use crate::kept::KeepsQueries as _;
use crate::kv::DeferredModEvents;
use crate::math;
use crate::script::{self, CampaignScriptState, CellScriptState, Pending};
use crate::snapshot::{ModPause, Snapshot, Spawned, Stash};
use crate::universe_band::{Band, Body, Candidate, Combatant};
use crate::universe_io::{UniverseHead, encode_portal, encode_transitions};
use crate::universe_modules::{Leavers, standing_still};
use crate::universe_ramps::{is_ramp, lets_over};
use crate::universe_riders::{Riders, is_measured_from};
use crate::universe_space::SpaceLife;
use crate::universe_stash::{StashedCellEntry, encode_cell_frame};
use crate::universe_travel::TravelEvent;
use crate::universe_traveller::Traveller;
use crate::universe_waits::{PortalWaits, Waiting, locked_with, with_locked, with_partners};
use crate::wire::Writer;
use crate::world::craft_facts::{CellPlace, OwnShip};
use crate::world::craft_repairs::FromInside;
use crate::world::craft_seats::{Insides, Late};
use crate::world::falls::Lost;
use crate::world::mod_campaign::{self, ModRequests};
use crate::world::mod_factions;
use crate::world::modes::is_switch_blocked;
use crate::world::scripts::Scripts;
use crate::world::sim_v7::ModPauseState;
use crate::world::state::Underway;
use crate::world::{Level, Module, SimWorld, StepReason, WorldConfig};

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

/// Lazy, shared cache for a [`UniverseStep`]'s universe hash and per-cell
/// snapshot hashes so live hosts that never inspect hashes pay zero BLAKE3
/// cost, and recordings compute each cell's hash at most once.
#[derive(Clone)]
struct UniverseHashes {
    /// Encoded multi-cell header bytes fed into BLAKE3 before per-cell hashes,
    /// or `None` in single-cell mode where `universe_hash()` equals the primary
    /// cell's `Snapshot::hash()`.
    prefix: Option<Arc<[u8]>>,
    cached: Arc<OnceLock<(SnapshotHash, BTreeMap<CellId, SnapshotHash>)>>,
}

impl UniverseHashes {
    fn single_cell() -> Self {
        Self {
            prefix: None,
            cached: Arc::new(OnceLock::new()),
        }
    }

    fn multi_cell(prefix: Arc<[u8]>) -> Self {
        Self {
            prefix: Some(prefix),
            cached: Arc::new(OnceLock::new()),
        }
    }
}

/// Output of one [`Universe::step`] tick across all active cells.
#[derive(Clone)]
pub struct UniverseStep {
    pub tick: u64,
    pub time_ms: u64,
    pub primary_cell: CellId,
    pub snapshots: BTreeMap<CellId, Arc<Snapshot>>,
    pub crossings: Vec<CrossingEntry>,
    /// Whether a cell leased ids at the start of this tick. Every cell's
    /// snapshot then has a new end of the leased ids.
    pub leased: bool,
    hashes: UniverseHashes,
}

impl UniverseStep {
    /// Deterministic hash of the universe after this tick (`Snapshot::hash` of
    /// the sole cell in single-cell mode, or the multi-cell fold). Computed on
    /// first demand and cached.
    pub fn universe_hash(&self) -> SnapshotHash {
        self.hashes().0
    }

    /// Deterministic hash of `cell`'s snapshot after this tick, sharing work
    /// with [`Self::universe_hash`].
    pub fn cell_hash(&self, cell: CellId) -> Option<SnapshotHash> {
        self.hashes().1.get(&cell).copied()
    }

    fn hashes(&self) -> &(SnapshotHash, BTreeMap<CellId, SnapshotHash>) {
        self.hashes.cached.get_or_init(|| {
            let cell_hashes: BTreeMap<CellId, SnapshotHash> = self
                .snapshots
                .iter()
                .map(|(&cid, snap)| (cid, snap.hash()))
                .collect();
            let universe_hash = match &self.hashes.prefix {
                None => cell_hashes[&self.primary_cell],
                Some(prefix) => {
                    let mut hasher = blake3::Hasher::new();
                    hasher.update(prefix);
                    hasher.update(&(cell_hashes.len() as u32).to_le_bytes());
                    for (cid, hash) in &cell_hashes {
                        hasher.update(&cid.0.to_le_bytes());
                        hasher.update(&hash.0);
                    }
                    SnapshotHash(*hasher.finalize().as_bytes())
                }
            };
            (universe_hash, cell_hashes)
        })
    }
}

/// Multi-cell simulation coordinator (`PR 4.1a`).
pub struct Universe {
    mode: UniverseMode,
    universe_seed: u64,
    campaign: CampaignState,
    id_allocator: CampaignIdAllocator,
    frames: BTreeMap<CellId, CellFrame>,
    portals: Vec<Portal>,
    cells: BTreeMap<CellId, CellWorld>,
    stashed_cells: crate::universe_stash::IncrementalStash,
    primary_cell: CellId,
    last_crossings: Vec<CrossingEntry>,
    /// Which cell each entity and each seat is in (updated every Step 1 & Step 4).
    index: CellIndex,
    /// The threads that step the cells.
    pool: CellPool,
    /// Whom a script's `StartNewModule` moves.
    transition_rule: TransitionRule,
    /// The modules that scripts sent players to, until the host moves them
    /// (`M4-14`).
    transitions: Vec<ModuleTransition>,
    /// What the universe knows of the players of each of `transitions`, in the same order.
    pub(crate) leavers: Vec<Leavers>,
    /// The universe itself brings players to another module, and no host has to stop it for
    /// that ([`Self::set_moves_players`]).
    pub(crate) moves_players: bool,
    /// The campaign as every cell last got it: what a cell changed is told from
    /// it. A universe of one cell has none, since its cell keeps the campaign.
    applied: Option<Arc<CampaignState>>,
    /// Per-entity tick deadline preventing immediate portal bounce-back (`M7`).
    crossing_cooldown: BTreeMap<SimId, u64>,
    /// How many times a cell did a tick again ([`Self::redone_ticks`]).
    redone_ticks: u64,
    pub(crate) waits: PortalWaits,
    pub(crate) space: SpaceLife,
    /// What happened to travelling ships in the last tick.
    pub(crate) travels: Vec<TravelEvent>,
    /// What the ships that fly on their own did in the last tick.
    pub(crate) traffic_told: Vec<space_api::TrafficEvent>,
    /// The events of mods since the host last took them ([`Self::keep_mod_events`]). None when
    /// no host wants them.
    pub(crate) kept_events: Option<Vec<DeferredModEvent>>,
}

/// What step 1 decided for every cell. A cell that does the tick again gets the
/// same.
struct TickPlan {
    tick: u64,
    msec: u32,
    reason: StepReason,
    /// The time after this tick.
    time_ms: u64,
    paused_by: Option<Seat>,
    mod_pause: Option<ModPause>,
    solo: bool,
    lost: Option<u64>,
    /// The cells that do not stop for their conversations.
    never_stop: BTreeSet<CellId>,
    /// The cells whose players all wait for another area. Their time stands still.
    held: BTreeSet<CellId>,
    party: Arc<PartyFacts>,
    neighbors: BTreeMap<CellId, PortalNeighborView>,
    inputs: BTreeMap<CellId, TickInput>,
    /// How things fall in each cell. A cell that is not here has the gravity of
    /// the games.
    physics: BTreeMap<CellId, CellPhysics>,
    /// The crafts that have an inside of their own.
    insides: Insides,
    /// The cells inside of ships.
    decks: BTreeSet<CellId>,
    /// What characters in there repair.
    repairs: FromInside,
    /// Where the cells are in the galaxy. It is empty in a game without mods that could ask.
    places: BTreeMap<CellId, CellPlace>,
    /// The ship around each cell that is the inside of one, for the scripts in there. It is
    /// empty when no script knows vehicles.
    own_ships: BTreeMap<CellId, OwnShip>,
    /// The players in each cell whose clients do not have it yet ([`PortalWaits::late`]).
    late: BTreeMap<CellId, Late>,
}

impl TickPlan {
    /// Puts into `campaign` what [`Self::step`] puts into a cell, so that a
    /// difference after the tick is the cell's own.
    fn settle(&self, campaign: &mut CampaignState) {
        campaign.paused_by = self.paused_by;
        campaign.mod_pause = self.mod_pause;
        campaign.scripts.party.solo = self.solo;
        campaign.lost = self.lost;
    }

    /// Steps one cell.
    fn step(&self, cell: &mut CellWorld) {
        let id = cell.cell_id();
        let world = &mut cell.sim_mut().world;
        world.resource_mut::<PartyState>().paused_by = self.paused_by;
        *world.resource_mut::<ModPauseState>() = ModPauseState::from_snapshot(self.mod_pause);
        world.resource_mut::<Lost>().0 = self.lost;
        {
            let state = &mut world.resource_mut::<Scripts>().state;
            state.party.solo = self.solo;
            // B2 (Opus review): stamp the active cell ID so every `Delayed`,
            // `Pending`, and `Action::Code` created in Step 2 records its true origin!
            state.current_cell = id;
            state.time_runs_on = self.never_stop.contains(&id);
        }
        *world.resource_mut::<UniversePartyView>() =
            UniversePartyView::new(id, Arc::clone(&self.party));
        let neighbors = self.neighbors.get(&id);
        *world.resource_mut::<PortalNeighborView>() =
            neighbors.map_or_else(Default::default, Clone::clone);
        if let Some(physics) = self.physics.get(&id) {
            *world.resource_mut::<CellPhysics>() = *physics;
        }
        *world.resource_mut::<Insides>() = self.insides.seen_from(self.decks.contains(&id));
        *world.resource_mut::<FromInside>() = self.repairs.clone();
        *world.resource_mut::<CellPlace>() = self
            .places
            .get(&id)
            .copied()
            .unwrap_or_else(CellPlace::default);
        *world.resource_mut::<OwnShip>() = self
            .own_ships
            .get(&id)
            .cloned()
            .unwrap_or_else(OwnShip::default);
        *world.resource_mut::<Late>() = self.late.get(&id).cloned().unwrap_or_else(Late::default);

        // B4 (Opus review): a paused cell takes its step too, as a paused world
        // alone does. Its time stands still, and only the actions a pause lets
        // through are carried out.
        let none = TickInput::default();
        let input = self.inputs.get(&id).unwrap_or(&none);
        let msec = match self.held.contains(&id) {
            true => 0,
            false => self.msec,
        };
        step_cell(cell, self.tick, input, msec, self.reason);

        let world = &mut cell.sim_mut().world;
        // Enforce canonical universe `time_ms` (never multiplied by N cells!).
        let mut clock = world.resource_mut::<Clock>();
        (clock.tick, clock.time_ms) = (self.tick, self.time_ms);
        // Re-enforce universe defeat (`S11`) so an individual cell where only
        // one split-party seat went down cannot falsely trigger Game Over!
        world.resource_mut::<Lost>().0 = self.lost;
    }
}

/// Inserts everybody and everything in `cell` into `out`, with places measured
/// from the root's origin.
fn collect_everybody_in(
    cell: &mut CellWorld,
    to_root: RigidXform,
    out: &mut BTreeMap<SimId, ActiveEntityEntry>,
) {
    let id = cell.cell_id();
    let world = cell.peek();
    let mut all = world.kept::<(
        &Id,
        Option<&Avatar>,
        Option<&Player>,
        Option<&Placed>,
        Option<&Fighting>,
    )>();
    for (of, avatar, player, placed, fighting) in all.iter(world) {
        let place = match (player, placed) {
            (Some(player), _) => player.0.origin,
            (None, Some(placed)) => placed.0.map(|metres| metres / UNIT),
            (None, None) => [0.0; 3],
        };
        out.insert(
            of.0,
            ActiveEntityEntry {
                id: of.0,
                cell: id,
                root_pos_units: to_root.apply_units(place),
                alive: fighting.is_none_or(|fighting| fighting.0.alive()),
                downed: fighting.is_some_and(|fighting| fighting.0.downed()),
                in_party: avatar.is_some()
                    || fighting.is_some_and(|fighting| fighting.0.mind.leader.is_some()),
                seat: avatar.map(|avatar| avatar.0),
            },
        );
    }
}

/// Steps one cell. A script that an event queued names no cell, so it gets the
/// cell it was queued in.
fn step_cell(cell: &mut CellWorld, tick: u64, input: &TickInput, msec: u32, reason: StepReason) {
    cell.free_the_gone();
    if tick.is_multiple_of(FORGETS_EVERY) {
        cell.forget_the_past();
    }
    let id = cell.cell_id();
    let unnamed =
        |pending: &&mut Pending| pending.origin_cell == CellId::ROOT && id != CellId::ROOT;
    let waiting = &mut cell.sim_mut().world.resource_mut::<Scripts>().state.pending;
    // Those of the root cell itself that came along with a character.
    let roots: Vec<Pending> = (waiting.iter_mut().filter(unnamed))
        .map(|pending| pending.clone())
        .collect();
    cell.sim_mut().advance_only(tick, input, msec, reason);
    let waiting = &mut cell.sim_mut().world.resource_mut::<Scripts>().state.pending;
    for pending in waiting.iter_mut().filter(unnamed) {
        if !roots.contains(pending) {
            pending.origin_cell = id;
        }
    }
}

/// A shot or a power from another cell reaches `target` in this one (`H4` /
/// `H9`). Its damage was settled where it was fired.
fn strike_across(
    cell: &mut CellWorld,
    (attacker, target): (SimId, SimId),
    damage: i32,
    knockdown_ms: u64,
) {
    let rules = Arc::clone(&cell.sim().world.resource::<sim_world::RuleBookRes>().0);
    let world = &mut cell.sim_mut().world;
    let clock = *world.resource::<Clock>();
    let mut bodies = world.kept::<(
        &Id,
        Option<&Avatar>,
        Option<&Object>,
        Option<&PlayerSheet>,
        &mut Fighting,
    )>();
    let Some((_, avatar, object, sheet, mut fighting)) =
        (bodies.iter_mut(world)).find(|(id, ..)| id.0 == target)
    else {
        return;
    };
    let fighter = &mut fighting.0;
    let toughness = object
        .and_then(|object| object.facts.as_ref())
        .map(|facts| facts.toughness);
    // H1 (Opus review): respect plot immunity and min-1-HP flags!
    if !fighter.alive() || toughness.is_some_and(|toughness| toughness.plot) {
        return;
    }
    let mut sheet = sheet_of(sheet, object);
    if toughness.is_some_and(|toughness| toughness.min_one_hp) {
        sheet.flags |= flags::MIN_ONE_HP;
    }
    let member = match avatar {
        Some(_) => Member::Player,
        None if fighter.mind.leader.is_some() => Member::Companion,
        None => Member::Outsider,
    };
    let blow = Blow {
        attacker: Some(attacker),
        relation: Relation::Hostile,
        source: Source::PreResolved(PreResolved {
            damage,
            damage_type: None,
            delivery: None,
            outcome: Outcome::Hit,
            weapon_like: true,
            triggers_shields: false,
            stages_death: false,
            scales_difficulty: false,
            mitigated: true,
            shield_drain: 0,
            first_attack: false,
            off_hand: false,
            silent: false,
            aimed: false,
        }),
        location: Location::None,
        direction: None,
        sneak: 0,
        aim: 0,
    };
    let assessed = Assessed {
        outcome: Outcome::Hit,
        damage,
        push: None,
        saved: false,
        damage_type: None,
        status: None,
    };
    let now = clock.time_ms;
    apply(&blow, assessed, &sheet, fighter, now, clock.tick, member);
    fighter.last_attacker = Some((attacker, now));
    fighter.combat_until = now + rules.combat.timing.combat_ms;
    if knockdown_ms > 0 && fighter.alive() {
        fighter.knock_down(now, knockdown_ms);
    }
}

/// Returns whether `fighter` is in an active close-quarters JA engagement
/// that must stay pinned to a single cell (`B5` / `S4`). One who only stands
/// there with a drawn lightsaber is not.
pub(crate) fn seam_engagement(fighter: &sim_world::Fighter, now_ms: u64) -> bool {
    fighter.saber.lock.is_some()
        || fighter.is_held()
        || fighter.force.gripped_by.is_some()
        || fighter.force.channel.is_some()
        || !fighter.saber.current_move.idle()
        || (fighter.swung_at > 0 && fighter.swung_at.saturating_add(450) > now_ms)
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
        let mut frames = BTreeMap::new();
        frames.insert(cell_id, cell.sim().level().frame(cell_id));
        let mut cells = BTreeMap::new();
        cells.insert(cell_id, cell);
        let mut universe = Self {
            mode: UniverseMode::SingleCell,
            universe_seed,
            campaign,
            id_allocator: CampaignIdAllocator::default(),
            frames,
            portals: Vec::new(),
            cells,
            stashed_cells: crate::universe_stash::IncrementalStash::default(),
            primary_cell: cell_id,
            last_crossings: Vec::new(),
            index: CellIndex::default(),
            pool: CellPool::default(),
            transition_rule: TransitionRule::default(),
            transitions: Vec::new(),
            leavers: Vec::new(),
            moves_players: false,
            applied: None,
            crossing_cooldown: BTreeMap::new(),
            redone_ticks: 0,
            waits: PortalWaits::default(),
            space: SpaceLife::default(),
            travels: Vec::new(),
            traffic_told: Vec::new(),
            kept_events: None,
        };
        universe.rebuild_entity_index();
        universe
    }

    /// Creates a multi-cell [`Universe`] with `max_active_cells`, initial root
    /// cell `root_id`, and frame `root_frame`. A limit that is not from 1 to
    /// `MAX_ACTIVE_CELLS` is an error.
    pub fn new_multi_cell(
        max_active_cells: u16,
        root_id: CellId,
        root_frame: CellFrame,
        config: WorldConfig,
        level: Level,
    ) -> Result<Self, InstallError> {
        let mode = UniverseMode::multi_cell(max_active_cells)?;
        level.check_areas(max_active_cells)?;
        let mut cell = CellWorld::new(root_id, config, level)?;
        let (shared, authority) = derive_cell_rng_streams(config.seed, root_id);
        {
            let mut streams = cell.sim_mut().world.resource_mut::<Streams>();
            streams.shared = shared;
            streams.authority = authority;
        }
        let root_frame = cell.sim().level().fill(root_frame.checked()?);
        let mut u = Self::from_single_cell(cell, config.seed);
        u.set_mode(mode)?;
        u.frames.insert(root_id, root_frame);
        Ok(u)
    }

    pub fn mode(&self) -> UniverseMode {
        self.mode
    }

    /// Switches between one cell and several. A universe that goes back to one
    /// cell stores its other cells first. Nothing changes when the limit of
    /// active cells is not from 1 to `MAX_ACTIVE_CELLS`, or lower than the
    /// number of cells that are active.
    pub fn set_mode(&mut self, mode: UniverseMode) -> Result<(), OutOfLimits> {
        if mode.is_multi_cell() {
            mode.checked()?.check_active(self.cells.len())?;
        }
        match (self.mode.is_multi_cell(), mode.is_multi_cell()) {
            (false, true) => self.begin_sharing(),
            (true, false) => self.end_sharing(),
            _ => {}
        }
        self.mode = mode;
        Ok(())
    }

    /// From now on up to `most` cells can run at once. A save has the number of the game that
    /// wrote it, and more players can be in the game that loads it. When more cells than `most`
    /// run already, they go on, and no other one can run beside them.
    pub fn set_most_cells(&mut self, most: u16) -> Result<(), OutOfLimits> {
        let running = u16::try_from(self.cells.len()).unwrap_or(u16::MAX);
        self.set_mode(UniverseMode::multi_cell(most.max(running))?)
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

    pub fn id_allocator(&self) -> &CampaignIdAllocator {
        &self.id_allocator
    }

    /// A permanent number for something that is in no cell.
    pub(crate) fn name_thing(&mut self) -> Option<sim_core::UniverseId> {
        self.id_allocator.name_thing()
    }

    pub(crate) const fn waits(&self) -> &PortalWaits {
        &self.waits
    }

    pub(crate) fn crossing_cooldown(&self) -> &BTreeMap<SimId, u64> {
        &self.crossing_cooldown
    }

    pub fn frames(&self) -> &BTreeMap<CellId, CellFrame> {
        &self.frames
    }

    pub fn portals(&self) -> &[Portal] {
        &self.portals
    }

    /// Adds a portal whose boxes are given in the frames as they are now. A
    /// portal whose two boxes are at the same place is refused, because it has
    /// no direction. A cell that the universe does not know yet has no place, so
    /// a portal to it is not looked at in this way.
    pub fn add_portal(&mut self, portal: PortalSpec) -> Result<(), OutOfLimits> {
        let mut portal = Portal::new(portal).checked()?;
        portal.check_direction(&self.frames)?;
        portal.settle(&self.frames);
        self.portals.push(portal.checked()?);
        Ok(())
    }

    /// Puts `wanted` in the place of all portals that `replaces` names. A portal
    /// that is wanted again stays as it is.
    pub fn replace_portals(&mut self, mut wanted: Vec<Portal>, replaces: impl Fn(&Portal) -> bool) {
        wanted.sort_by_key(|portal| portal.spec.id);
        let same = |(old, new): (&Portal, &Portal)| {
            (&old.spec, old.joint, old.rest) == (&new.spec, new.joint, new.rest)
        };
        let had = || self.portals.iter().filter(|portal| replaces(portal));
        if had().count() == wanted.len() && had().zip(&wanted).all(same) {
            return;
        }
        self.portals.retain(|portal| !replaces(portal));
        for mut portal in wanted {
            if portal.ride(&self.frames).is_some() {
                self.portals.push(portal);
            }
        }
    }

    /// Gives a cell that this universe knows another frame. Its portals stay
    /// where they are.
    pub(crate) fn set_frame(&mut self, frame: CellFrame) {
        self.frames.insert(frame.id, frame);
        self.settle_portals(frame.id);
    }

    /// How many frames there are above `frame`.
    pub(crate) fn frames_above(&self, frame: &CellFrame) -> usize {
        let parent = frame.parent;
        parent.map_or(0, |parent| frame_and_parents(&self.frames, parent).count())
    }

    /// The portals of the cell `gone` are portals of `keep` from now on, and stay
    /// where they are. A portal between the two cells is of no use any longer.
    pub(crate) fn hand_over_portals(&mut self, gone: CellId, keep: CellId) {
        let Some(way) = frame_xform(&self.frames, gone, keep) else {
            return;
        };
        let frames = &self.frames;
        self.portals.retain_mut(|portal| {
            if !portal.joins(gone) {
                return true;
            }
            !portal.joins(keep) && portal.hand_over((gone, keep), way, frames).is_some()
        });
    }

    /// Lets the portals of `cell_id`, whose frame is new, stay where they are.
    fn settle_portals(&mut self, cell_id: CellId) {
        for portal in (self.portals.iter_mut()).filter(|portal| portal.joins(cell_id)) {
            portal.settle(&self.frames);
        }
    }

    /// The modules that the party left before it had several cells.
    pub(crate) fn modules_left(&self) -> Stash {
        (self.cells.get(&self.primary_cell)).map_or_else(Stash::default, |cell| {
            cell.sim().world.resource::<Module>().stash.clone()
        })
    }

    pub fn cell(&self, id: CellId) -> Option<&CellWorld> {
        self.cells.get(&id)
    }

    pub fn cell_mut(&mut self, id: CellId) -> Option<&mut CellWorld> {
        self.cells.get_mut(&id)
    }

    /// What the code of each mod cost in all active cells together ([`SimWorld::mod_costs`]), in
    /// the order of the mods.
    pub fn mod_costs(&self) -> Vec<crate::events::ModCost> {
        let mut counted = std::collections::BTreeSet::new();
        let mut all = BTreeMap::<u32, crate::events::ModCost>::new();
        for cell in self.cells.values() {
            for cost in cell.sim().mod_costs_beside(&mut counted) {
                match all.entry(cost.mod_index) {
                    std::collections::btree_map::Entry::Vacant(free) => {
                        free.insert(cost);
                    }
                    std::collections::btree_map::Entry::Occupied(mut same) => {
                        same.get_mut().join(cost);
                    }
                }
            }
        }
        all.into_values().collect()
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

    /// Goes on as the universe that `head` was saved from. The primary cell is
    /// back already, and the other cells follow (`insert_restored_cell`). Its
    /// portals do not wait for clients, because only a host that has clients can
    /// say what they loaded. It turns that on again (`set_portals_wait`).
    pub(crate) fn resume(&mut self, head: &UniverseHead, scripts: CampaignScriptState) {
        self.mode = head.mode;
        self.id_allocator = head.id_allocator.clone();
        self.crossing_cooldown = head.crossing_cooldown.clone();
        self.transition_rule = head.transition_rule;
        self.transitions = head.transitions.clone();
        self.leavers = head.leavers.clone();
        self.moves_players = head.moves_players;
        self.frames = head.frames.clone();
        self.portals = head.portals.clone();
        self.space = head.space.clone();
        self.stashed_cells = head.stashed.clone();
        self.campaign.clock.tick = head.tick;
        self.campaign.clock.time_ms = head.time_ms;
        self.campaign.paused_by = head.paused_by;
        self.campaign.lost = head.lost;
        self.campaign.scripts = scripts;
        self.campaign.stash = head.modules_left.clone();
        self.campaign.mod_kv.replace_tables(&head.mod_tables);
        for cell in self.cells.values_mut() {
            let world = &mut cell.sim_mut().world;
            world.resource_mut::<Module>().stash = head.modules_left.clone();
            (world.resource_mut::<ModKvStore>()).replace_tables(&head.mod_tables);
        }
        if head.mode.is_multi_cell() {
            self.leave_cells_their_own();
        }
    }

    /// Makes `cell` one of the active cells. `frame` is for a cell that this
    /// universe does not know yet. For any other, the universe's own is newer,
    /// because the origins that depend on a moved cell move with it.
    pub(crate) fn insert_restored_cell(
        &mut self,
        cell_id: CellId,
        frame: CellFrame,
        mut cell: CellWorld,
    ) {
        campaign_merge::publish(&self.campaign, &mut cell.sim_mut().world);
        self.stashed_cells.remove(&cell_id);
        if let Entry::Vacant(unknown) = self.frames.entry(cell_id) {
            unknown.insert(frame);
            self.settle_portals(cell_id);
        }
        self.cells.insert(cell_id, cell);
        self.fill_frame(cell_id);
        self.tell_leased_end();
        self.update_entity_index();
    }

    /// The frame of the active cell `cell_id` gets the gravity and the medium of its area. A mod
    /// can have changed them since the cell was saved.
    pub(crate) fn fill_frame(&mut self, cell_id: CellId) {
        if let (Some(cell), Some(frame)) = (self.cells.get(&cell_id), self.frames.get_mut(&cell_id))
        {
            *frame = cell.sim().level().fill(*frame);
        }
    }

    /// Puts `world` in the place of the one in the active cell `cell_id`. It is the same world out
    /// of a save, after somebody changed who plays and who is in the party. The story, the party
    /// and the time of all cells are those of `world` from now on.
    pub fn put_world(&mut self, cell_id: CellId, world: SimWorld) -> Result<(), String> {
        let had = self.cells.get(&cell_id).map(|cell| cell.sim().cell_ids());
        let had = had.ok_or_else(|| format!("cell {} does not run", cell_id.0))?;
        let ids = had.counted_on(&world.cell_ids());
        let ids = ids.ok_or("the world of the save has numbers that other areas can have")?;
        let mut cell = CellWorld::from_sim(cell_id, world);
        cell.sim_mut().set_cell_ids(ids);
        self.campaign = cell.extract_campaign();
        self.primary_cell = cell_id;
        self.cells.insert(cell_id, cell);
        for (id, other) in &mut self.cells {
            if *id != cell_id {
                campaign_merge::publish(&self.campaign, &mut other.sim_mut().world);
            }
        }
        if self.applied.is_some() {
            // All cells have this campaign now. Without this line, each of them would seem to have
            // got everything that is new in it.
            self.leave_cells_their_own();
            self.applied = Some(Arc::new(self.campaign.clone()));
        }
        self.refill_leases();
        self.rebuild_entity_index();
        Ok(())
    }

    /// The ids that `cell_id` still has to give out. `None` when this universe
    /// has no such cell.
    pub(crate) fn cell_ids(&self, cell_id: CellId) -> Option<CellIds> {
        let active = self.cells.get(&cell_id).map(|cell| cell.sim().cell_ids());
        active.or_else(|| Some(self.stashed_cells.get(&cell_id)?.sources.ids))
    }

    /// Throws away the stored cell `cell_id` for good. Its frame and its portals
    /// go too, and other cells can lease the ids it never gave out. A cell on
    /// which another cell's frame depends stays.
    pub fn discard_stored_cell(&mut self, cell_id: CellId) -> Result<(), String> {
        let depends = |frame: &&CellFrame| {
            frame.parent == Some(cell_id)
                || matches!(frame.motion, FrameMotion::Anchored { cell, .. } if cell == cell_id)
        };
        if let Some(other) = (self.frames.values()).find(|f| f.id != cell_id && depends(f)) {
            return Err(format!(
                "cannot discard cell {cell_id:?}: the frame of cell {:?} depends on it",
                other.id
            ));
        }
        let entry = (self.stashed_cells.remove(&cell_id))
            .ok_or_else(|| format!("cannot discard cell {cell_id:?}: it is not stored"))?;
        self.id_allocator.give_back(&entry.sources.ids);
        self.frames.remove(&cell_id);
        self.portals
            .retain(|portal| ![portal.spec.cell_a, portal.spec.cell_b].contains(&cell_id));
        self.tell_leased_end();
        Ok(())
    }

    pub(crate) fn seats(&self) -> &BTreeMap<Seat, CellId> {
        &self.index.seats
    }

    pub fn seat_cell(&self, seat: Seat) -> Option<CellId> {
        self.index.seats.get(&seat).copied()
    }

    pub fn entity_cell(&self, id: SimId) -> Option<CellId> {
        self.index.entities.get(&id).copied()
    }

    /// Steps the cells on up to `threads` threads, with the one of the caller.
    /// By default there is one for each processor core, but not more than 8.
    /// The number changes nothing in the game.
    pub fn set_threads(&mut self, threads: usize) {
        self.pool = CellPool::of_width(threads);
    }

    pub fn last_crossings(&self) -> &[CrossingEntry] {
        &self.last_crossings
    }

    /// How many times a cell did a tick again since this universe was made or
    /// loaded, because another cell had already taken the same thing. It is no
    /// state: it is neither saved nor hashed.
    pub fn redone_ticks(&self) -> u64 {
        self.redone_ticks
    }

    /// Whom a script's `StartNewModule` moves.
    pub fn transition_rule(&self) -> TransitionRule {
        self.transition_rule
    }

    /// The host sets this before the first tick, by the project that is played.
    /// The KOTOR and TSL campaigns need the default, which moves everybody.
    pub fn set_transition_rule(&mut self, rule: TransitionRule) {
        self.transition_rule = rule;
    }

    /// The modules that scripts sent players to, in the order in which they
    /// asked (`M4-14`). There is at most one for each group of players
    /// ([`TransitionRule`]), and the first script to ask for a group wins.
    pub fn module_transitions(&self) -> &[ModuleTransition] {
        &self.transitions
    }

    /// The seats that `transition` moves, by rising number. They are the ones
    /// in its cell, or all when it moves everybody. With
    /// [`TransitionRule::CallersGroup`] they are those of the caller's group in its cell.
    pub fn movers(&self, transition: &ModuleTransition) -> Vec<Seat> {
        let mut movers: Vec<Seat> = (self.transitions.iter().enumerate())
            .filter(|(_, waiting)| *waiting == transition)
            .flat_map(|(nth, _)| self.movers_of(nth))
            .collect();
        movers.sort_unstable();
        movers.dedup();
        movers
    }

    /// The seats that the transition with the number `nth` moves, by rising number.
    pub(crate) fn movers_of(&self, nth: usize) -> Vec<Seat> {
        let cell = self.transitions[nth].cell;
        let group = self.leavers[nth].seats.as_ref();
        (self.index.seats.iter())
            .filter(|(_, home)| cell.is_none_or(|cell| cell == **home))
            .filter(|(seat, _)| group.is_none_or(|group| group.contains(seat)))
            .map(|(seat, _)| *seat)
            .collect()
    }

    /// Takes the first of [`Self::module_transitions`], once the host moves
    /// those players.
    pub fn take_module_transition(&mut self) -> Option<ModuleTransition> {
        (!self.transitions.is_empty()).then(|| self.end_transition(0))
    }

    /// Nobody waits any longer for the transition with the number `nth`.
    pub(crate) fn end_transition(&mut self, nth: usize) -> ModuleTransition {
        self.leavers.remove(nth);
        self.transitions.remove(nth)
    }

    pub(crate) fn add_transition(&mut self, transition: ModuleTransition, leavers: Leavers) {
        self.transitions.push(transition);
        self.leavers.push(leavers);
    }

    /// Drops the transitions that `is_dropped` picks. Returns whether there was one.
    pub(crate) fn drop_transitions(
        &mut self,
        is_dropped: impl Fn(&ModuleTransition) -> bool,
    ) -> bool {
        let waiting = self.transitions.len();
        for nth in (0..waiting).rev() {
            if is_dropped(&self.transitions[nth]) {
                self.end_transition(nth);
            }
        }
        self.transitions.len() < waiting
    }

    /// Drops what a script of `cell` asked for with `StartNewModule`, because
    /// the host does not move those players. They play on, and the script has to
    /// ask again. Returns whether there was a request of `cell` alone. A
    /// recording has it as `RecordedCellLifecycle::RefuseModule`.
    pub fn refuse_module_transition(&mut self, cell: CellId) -> bool {
        self.drop_transitions(|asked| asked.cell == Some(cell))
    }

    /// The character `id` in a cell next to `cell`, as the mods of `cell` read it,
    /// and the way to that cell.
    pub fn next_door(&self, cell: CellId, id: SimId) -> Option<(&PortalNeighbor, &SeamEntityPose)> {
        let world = &self.cells.get(&cell)?.sim().world;
        world.resource::<PortalNeighborView>().find_entity(id)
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
        let Some((nbr, pose)) = self.next_door(src_cell, target_id) else {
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

    /// Spawns a `Bolt(Missile)` inside an active cell, numbered by the cell.
    /// `None` when there is no such cell, or when it has no ids left.
    pub fn spawn_bolt_in_cell(
        &mut self,
        cell_id: CellId,
        missile: sim_world::Missile,
    ) -> Option<SimId> {
        let cell = self.cells.get_mut(&cell_id)?;
        let world = &mut cell.sim_mut().world;
        let sim_id = world.resource_mut::<NextId>().take()?;
        world.spawn((Id(sim_id), Bolt(missile)));
        self.update_entity_index();
        Some(sim_id)
    }

    /// Puts a craft into an active cell, numbered by the cell. There is none
    /// without a body, without such a cell, or when the cell has no ids left.
    pub fn spawn_craft_in_cell(&mut self, cell_id: CellId, craft: &CraftState) -> Option<SimId> {
        let id = self.cells.get_mut(&cell_id)?.sim_mut().spawn_craft(craft)?;
        self.update_entity_index();
        Some(id)
    }

    /// The craft components of `id`, wherever it is.
    pub fn craft(&mut self, id: SimId) -> Option<CraftState> {
        let home = self.entity_cell(id)?;
        self.cells.get_mut(&home)?.sim_mut().craft(id)
    }

    /// Spawns a non-party NPC creature (`Object` + `Player` + `Fighting`) in `cell_id`
    /// and registers its `ObjectData` in `Module::instances` (`S2` / multi-cell fixtures).
    /// The cell numbers it. `None` when there is no such cell, or when it has no
    /// ids left.
    pub fn spawn_npc_in_cell(
        &mut self,
        cell_id: CellId,
        tag: &str,
        template: &str,
        origin_units: [f32; 3],
        hp: i32,
        faction: u8,
    ) -> Option<SimId> {
        let cell = self.cells.get_mut(&cell_id)?;
        let world = &mut cell.sim_mut().world;
        let sim_id = world.resource_mut::<NextId>().take()?;
        if !(world.resource::<Module>().instances).has_room_for(&[sim_id]) {
            return None;
        }
        let pos_m = [
            origin_units[0] * UNIT,
            origin_units[1] * UNIT,
            origin_units[2] * UNIT,
        ];
        let mut facts =
            crate::module::ObjectData::bare(crate::module::ObjectKind::Creature, tag, pos_m);
        facts.template = template.to_string();
        let facts = Arc::new(facts);
        // The level of the cell has no template for it either.
        let made = Spawned {
            kind: crate::module::ObjectKind::Creature,
            template: template.to_string(),
            yaw: 0.0,
            holds: Vec::new(),
        };
        let instances = &mut world.resource_mut::<Module>().instances;
        let obj_idx = instances.arrive(sim_id, made, Some(Arc::clone(&facts)));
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
        self.update_entity_index();
        Some(sim_id)
    }

    /// Queues a [`CampaignIntent`] into `cell_id`'s [`CampaignOverlay`].
    pub fn queue_cell_intent(&mut self, cell_id: CellId, intent: CampaignIntent) -> bool {
        let Some(cell) = self.cells.get_mut(&cell_id) else {
            return false;
        };
        // No snapshot has the queue.
        cell.peek().resource_mut::<CampaignOverlay>().push(intent);
        true
    }

    /// Flushes all pending per-cell [`CampaignOverlay`] intents through canonical
    /// Step 3 `(CellId, seq)` merge. A universe of one cell has none, because its
    /// cell writes to the campaign itself.
    pub fn flush_pending_intents(&mut self) {
        self.merge_cells();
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
    ///
    /// Only a tick checks that two cells do not take the same thing. When this
    /// spends the same credits or items in two cells before the next tick, both
    /// spend them and the purse stops at 0. Change what the party has in one
    /// cell only between two ticks.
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
        let world = self.cells.get_mut(&cell_id)?.peek();
        let mut q = world.kept::<(&Id, &Object)>();
        let idx = q
            .iter(world)
            .find(|(id, _)| id.0 == sim_id)
            .map(|(_, obj)| obj.index)?;
        world
            .resource::<Module>()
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

    /// Leases blocks of ids to the active cells, in ascending `CellId` order,
    /// until each has its reserve again (`B3`). Tells whether any got one. When
    /// the campaign has none left, a cell goes on with what it has, and says so
    /// in the log when it has nothing left either.
    pub(crate) fn refill_leases(&mut self) -> bool {
        let mut leased = false;
        for cell in self.cells.values_mut() {
            let before = cell.sim().cell_ids();
            let mut ids = before;
            let _none_left = self.id_allocator.refill(&mut ids).is_err();
            if ids != before {
                cell.sim_mut().set_cell_ids(ids);
                leased = true;
            }
        }
        self.tell_leased_end();
        leased
    }

    /// Which numbers nobody in this universe has used until now.
    pub(crate) fn numbers_left(&self) -> IdMarks {
        let stored = self.stashed_cells.values().map(|cell| cell.sources.ids);
        let cells: Vec<CellIds> = (self.cells.values())
            .map(|cell| cell.sim().cell_ids())
            .chain(stored)
            .collect();
        self.id_allocator.marks(&cells)
    }

    /// Goes on with the numbers that `marks` has. The others can have left this universe with a
    /// ship, and they can come back.
    pub(crate) fn skip_numbers(&mut self, marks: &IdMarks) -> Result<(), String> {
        let mut active: Vec<CellIds> = (self.cells.values())
            .map(|cell| cell.sim().cell_ids())
            .collect();
        self.id_allocator
            .skip_to(marks, active.iter_mut().chain(self.stashed_cells.ids_mut()));
        for (cell, ids) in self.cells.values_mut().zip(active) {
            cell.sim_mut().set_cell_ids(ids);
            let world = &mut cell.sim_mut().world;
            let next = &mut world.resource_mut::<Scripts>().state.next;
            if marks.is_after_order(*next) {
                *next = (self.id_allocator.open_orders())
                    .ok_or("no numbers for deferred commands are left")?;
            }
        }
        self.refill_leases();
        Ok(())
    }

    /// Tells every active cell the highest entity id leased so far. An entity
    /// that comes from another cell has an id below it.
    fn tell_leased_end(&mut self) {
        let end = self.mode.is_multi_cell().then(|| self.ids_end());
        for cell in self.cells.values_mut() {
            if cell.sim().world.resource::<NextId>().shared_end != end {
                cell.sim_mut().world.resource_mut::<NextId>().shared_end = end;
            }
        }
    }

    /// One past the highest id that an entity here can have. A ship from another universe
    /// of the server has an id that no cell here has leased.
    fn ids_end(&self) -> u32 {
        match self.id_allocator.share().is_whole() {
            true => self.id_allocator.leased_end(IdKind::Entity),
            false => IdKind::Entity.limit(),
        }
    }

    /// The rules the active cells play by.
    pub(crate) fn rules(&self) -> Arc<rules::RuleBook> {
        let cell = self.cells.get(&self.primary_cell);
        cell.map_or_else(
            || Arc::new(rules::RuleBook::defaults()),
            |cell| Arc::clone(&cell.sim().world.resource::<sim_world::RuleBookRes>().0),
        )
    }

    /// Activates a cell in `MultiCell` mode (Step 5 / host lifecycle).
    ///
    /// If `cell_id` was previously demoted into `stashed_cells`, restores its
    /// persisted snapshot, `CellScriptState`, and **persisted `Streams`** (`M8` / `S14`)
    /// so re-entering never replays identical RNG rolls! Otherwise initializes fresh
    /// deterministic `Streams` via `derive_cell_rng_streams(universe_seed, cell_id)`.
    ///
    /// When all places are taken, a room inside of a ship that nobody is in is stored for it.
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
        self.make_places(1);
        let max = usize::from(self.mode.max_active_cells());
        if self.cells.len() >= max {
            return Err(format!(
                "cannot activate cell {:?}: already at max_active_cells={max}",
                cell_id
            ));
        }
        self.bring_up(cell_id, frame, level, config)
    }

    /// Activates the cell, whatever the most active cells are. Only a cell that is gone
    /// before the next tick can be one too many.
    pub fn bring_up(
        &mut self,
        cell_id: CellId,
        frame: CellFrame,
        level: Level,
        config: WorldConfig,
    ) -> Result<(), String> {
        let rules = self.rules();
        let above = self.frames_above(&frame);
        if above > MOST_FRAMES_ABOVE {
            return Err(format!(
                "cannot activate cell {cell_id:?}: it would have {above} frames above it, and it can have {MOST_FRAMES_ABOVE}"
            ));
        }
        if let Some(stashed) = self.stashed_cells.get(&cell_id) {
            // A cell that does not come back stays in the stash.
            let mut state = stashed.decompress().map_err(|e| e.to_string())?;
            // What the party gained and lost meanwhile was told in the cells
            // where it happened. This one starts from what the party has now.
            state.scripts.watch.held = None;
            let cell = CellWorld::restore(
                cell_id,
                state,
                &stashed.sources,
                self.campaign.scripts.clone(),
                level,
                rules,
            )
            .map_err(|e| e.to_string())?;
            self.insert_restored_cell(cell_id, frame, cell);
            self.refill_leases();
            self.take_choices(cell_id);
            return Ok(());
        }

        // A cell visited for the first time. The seats live in other cells. The
        // campaign keeps its ids until the cell has come alive with all that its
        // module makes.
        let config = WorldConfig { seats: 0, ..config };
        let none_left =
            |what: &dyn std::fmt::Display| format!("cannot activate cell {cell_id:?}: {what}");
        let frame = frame.checked().map_err(|broken| none_left(&broken))?;
        let mut id_allocator = self.id_allocator.clone();
        let first_order = (id_allocator.open_orders())
            .ok_or_else(|| none_left(&"no numbers for its deferred commands are left"))?;
        let underway = Underway {
            cell: cell_id,
            campaign: &self.campaign,
            ids: id_allocator.open(),
            first_order,
            streams: derive_cell_rng_streams(self.universe_seed, cell_id),
        };
        let mut sim =
            SimWorld::make(config, level, rules, Some(underway)).map_err(|e| e.to_string())?;
        let mut ids = sim.cell_ids();
        if ids.has_refused() {
            return Err(none_left(&"its module needs more ids than are left"));
        }
        (id_allocator.settle(&mut ids)).map_err(|exhausted| none_left(&exhausted))?;
        sim.set_cell_ids(ids);
        let name = sim.level().name();
        if self.moves_players
            && (self.transitions.iter()).any(|asked| asked.module.eq_ignore_ascii_case(name))
        {
            sim.begins_later();
        }
        self.id_allocator = id_allocator;
        self.frames.insert(cell_id, sim.level().fill(frame));
        self.settle_portals(cell_id);
        self.cells
            .insert(cell_id, CellWorld::from_sim(cell_id, sim));
        self.tell_leased_end();
        // What its module did as it came alive reaches the other cells.
        self.merge_cells();
        self.update_entity_index();
        self.follow_anchors();
        self.take_choices(cell_id);
        Ok(())
    }

    /// The cell gets the choices of the host's player that are no part of the campaign, as the
    /// other cells have them. They are the settings of the mods, and whether the players see the
    /// replies that somebody chooses.
    fn take_choices(&mut self, cell_id: CellId) {
        let other = (self.cells.iter()).find(|(other, _)| **other != cell_id);
        let Some((settings, shows)) = other.map(|(_, cell)| {
            let sim = cell.sim();
            (sim.mod_settings().clone(), sim.shows_replies())
        }) else {
            return;
        };
        if let Some(cell) = self.cells.get_mut(&cell_id) {
            let sim = cell.sim_mut();
            *sim.mod_settings_mut() = settings;
            sim.set_show_replies(shows);
        }
    }

    /// The active cells with the character of a seat. The seat can be one whose
    /// player lost the connection. The own character of a player who plays a
    /// companion waits in its cell and counts too. None of these cells can be
    /// stored.
    pub fn cells_with_characters(&mut self) -> BTreeSet<CellId> {
        let mut found: BTreeSet<CellId> = self.index.seats.values().copied().collect();
        found.extend(self.cells.iter_mut().filter_map(|(id, cell)| {
            let world = cell.peek();
            let mut waiting = world.kept_filtered::<(), (With<Benched>, Allow<Away>)>();
            waiting.iter(world).next().map(|()| *id)
        }));
        found
    }

    /// Demotes an active cell into `stashed_cells`, preserving its exact `Streams`
    /// (`M8` / `S14`) and `CellScriptState` while refusing to demote a cell with
    /// the character of a seat (`cells_with_characters`).
    pub fn demote_cell(&mut self, cell_id: CellId) -> Result<(), String> {
        if self.cells.len() <= 1 {
            return Err("cannot demote the last active cell".into());
        }
        if self.cells_with_characters().contains(&cell_id) {
            return Err(format!(
                "cannot demote cell {:?}: occupied by a live seat",
                cell_id
            ));
        }
        if self.mode.is_multi_cell() {
            // What it changed since the last step stays with the others.
            self.merge_cells();
        }
        let entry = (self.packed(cell_id))
            .map_err(|broken| format!("cannot demote cell {cell_id:?}: {broken}"))?;
        self.take_out(cell_id);
        self.stashed_cells.insert(entry);
        Ok(())
    }

    /// The active cell as a stash keeps it.
    pub(crate) fn packed(&mut self, cell_id: CellId) -> Result<StashedCellEntry, String> {
        let cell = (self.cells.get_mut(&cell_id))
            .ok_or_else(|| format!("cell {:?} is not active", cell_id))?;
        let state = cell.state();
        let frame = self
            .frames
            .get(&cell_id)
            .copied()
            .unwrap_or_else(|| CellFrame::root(cell_id));
        let module_name = cell.sim().level().name().to_string();
        StashedCellEntry::compress(cell_id, frame, module_name, &state, cell.sources())
            .map_err(|broken| broken.to_string())
    }

    /// Keeps `entry` with the stored cells. Its cell is not active.
    pub(crate) fn keep_stored(&mut self, entry: StashedCellEntry) {
        self.frames.insert(entry.cell_id, entry.frame);
        self.stashed_cells.insert(entry);
    }

    /// Takes the cell out of the active ones.
    fn take_out(&mut self, cell_id: CellId) {
        self.gather_events_of(cell_id);
        self.cells.remove(&cell_id);
        if self.primary_cell == cell_id
            && let Some(&first) = self.cells.keys().next()
        {
            self.primary_cell = first;
        }
        self.index.forget(cell_id);
        // The clients drop a stored cell, so they load it again when it is back.
        self.waits.ready.retain(|(_, cell)| *cell != cell_id);
        self.waits.late.retain(|(_, cell)| *cell != cell_id);
    }

    /// Ends the cell with everything in it, whether it is active or stored. No other cell
    /// may depend on its frame. The answer is the ids that it never gave out.
    pub(crate) fn drop_cell(&mut self, cell_id: CellId) -> CellIds {
        let ids = self.cell_ids(cell_id).unwrap_or(CellIds::EMPTY);
        self.take_out(cell_id);
        self.stashed_cells.remove(&cell_id);
        self.frames.remove(&cell_id);
        self.portals.retain(|portal| !portal.joins(cell_id));
        self.space.end(cell_id);
        ids
    }

    /// Gives back ids that no cell gives out any longer.
    pub(crate) fn return_ids(&mut self, ids: &CellIds) {
        self.id_allocator.give_back(ids);
        self.tell_leased_end();
    }

    /// Changes the campaign between two ticks, in every cell.
    pub(crate) fn change_campaign(&mut self, change: impl FnOnce(&mut CampaignState)) {
        self.merge_outside_changes();
        change(&mut self.campaign);
        self.publish();
    }

    /// This universe gives out only the numbers of `share` from now on. It is false when it
    /// gave out others already.
    pub(crate) fn keep_to_share(&mut self, share: IdShare) -> bool {
        let keeps = self.id_allocator.keep_to(share);
        if keeps {
            self.space.handoffs.share = share;
            self.tell_leased_end();
        }
        keeps
    }

    /// All that this universe numbers from now on is out of `share`. No cell has leased an
    /// id yet.
    pub(crate) fn begin_share(&mut self, share: IdShare) {
        self.id_allocator = CampaignIdAllocator::of_share(share);
        self.space.handoffs.share = share;
    }

    /// The cell as the stash has it.
    pub(crate) fn stored(&self, cell_id: CellId) -> Option<&StashedCellEntry> {
        self.stashed_cells.get(&cell_id)
    }

    /// Moves the origin of the active cell `cell_id` by `steps` steps of
    /// [`sim_core::FRAME_STEP_MM`] on each axis. Everything stays where it is in
    /// the universe: every place that is measured from the origin moves the
    /// other way. A `f32` tells places far from the origin less exactly, so the
    /// host does this for a cell of open space whose crafts have flown far away.
    ///
    /// It is refused, and nothing changes, when the origin follows an entity,
    /// when the level has parts that stay where they were built, or when a mod
    /// has a row whose places cannot move.
    pub fn rebase_frame(&mut self, cell_id: CellId, steps: [i32; 3]) -> Result<(), String> {
        let refused = |why: &str| format!("cannot move the origin of cell {cell_id:?}: {why}");
        let too_far = || refused("it would be too far away");
        if !self.mode.is_multi_cell() {
            return Err(refused("this universe has one cell only"));
        }
        let (Some(cell), Some(frame)) = (self.cells.get(&cell_id), self.frames.get(&cell_id))
        else {
            return Err(refused("it is not active"));
        };
        if frame.motion != FrameMotion::Fixed {
            return Err(refused("it follows an entity"));
        }
        if frame.kind.has_static_level() || !cell.sim().level().is_open_space() {
            return Err(refused("its level has parts that stay where they are"));
        }
        let mut frame = *frame;
        let way = frame.move_origin(steps).ok_or_else(too_far)?;
        let mut frames = self.frames.clone();
        frames.insert(cell_id, frame);
        // Theirs are measured from this one.
        for child in (frames.values_mut()).filter(|frame| frame.parent == Some(cell_id)) {
            child.follow_parent(way).ok_or_else(too_far)?;
        }

        self.merge_outside_changes();
        let mut campaign = self.campaign.clone();
        let globals = &mut campaign.scripts;
        for (name, (at, _)) in globals.places.iter_mut() {
            let home = script::global(&globals.place_cells, name);
            if *home.unwrap_or(&CellId::ROOT) == cell_id {
                way.move_metres(at);
            }
        }
        let cell = self.cells.get_mut(&cell_id).expect("the cell is active");
        (cell.sim_mut().rebase(way, &campaign)).map_err(|why| refused(&why))?;
        self.frames = frames;
        for portal in &mut self.portals {
            portal.ride(&self.frames);
        }
        self.campaign = campaign;
        self.publish();
        Ok(())
    }

    /// Looks up which cell each entity and each seat is in, by looking at all of
    /// them.
    pub fn rebuild_entity_index(&mut self) {
        self.index = CellIndex::of(&mut self.cells);
    }

    /// Brings the index up to date. In a universe with several cells this looks
    /// only at those who came and went.
    pub(crate) fn update_entity_index(&mut self) {
        if self.mode.is_multi_cell() {
            self.index.follow(&mut self.cells);
        } else {
            self.rebuild_entity_index();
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
        self.travels.clear();
        self.traffic_told.clear();
        self.watch_events();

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
            self.gather_events();
            let mut snapshots = BTreeMap::new();
            snapshots.insert(cell_id, Arc::new(snap));
            return UniverseStep {
                tick,
                time_ms: self.campaign.clock.time_ms,
                primary_cell: cell_id,
                snapshots,
                crossings: Vec::new(),
                leased: false,
                hashes: UniverseHashes::single_cell(),
            };
        }

        // =====================================================================
        // STEP 1: Universe Authority — Leases, Band Rule, Clock, Pause, Routing
        // =====================================================================
        self.merge_outside_changes();
        self.follow_charts();
        for (_, act) in input.actions() {
            if let Action::Host(order) = act.bare()
                && let HostOrder::KeepActive { craft, keeps } = **order
            {
                self.keep_active(craft, keeps);
            }
        }
        let leased = self.refill_leases();
        self.update_entity_index();
        // Single-Authority Portal Band Rule (`B5` / `S4`): pull engaged melee /
        // saber-lock / grapple / Force-Grip fighters (or hostile fighters within
        // melee seam-band range) into the deterministic `portal.band_owner()` cell
        // BEFORE Step 2 runs, and pin them in `band_owner()` during Step 4!
        let (mut band_crossings, band_pinned) = self.enforce_single_authority_portal_band();
        let seats = self.seats_with_insides(input);
        band_crossings.extend(seats.went);

        // Handle universe-level Break / Resume / Solo actions ONCE (`B1` / `S12`).
        let cell_ids = self.active_cell_ids();
        let mut cell_inputs: BTreeMap<CellId, TickInput> = cell_ids
            .iter()
            .map(|&cid| (cid, TickInput::default()))
            .collect();

        let (homes, primary) = (self.seats().clone(), self.primary_cell);
        let cell_of = |seat: Seat| homes.get(&seat).copied().unwrap_or(primary);
        // Who waits for another area stands still and does nothing.
        let (gone_seats, held) = self.seats_on_their_way();
        for (seat, cmd) in input.iter() {
            if let Some(ci) = cell_inputs.get_mut(&cell_of(seat)) {
                let cmd = match gone_seats.contains(&seat) {
                    true => standing_still(cmd),
                    false => *cmd,
                };
                ci.insert(seat, cmd);
            }
        }
        for (seat, lag) in input.views() {
            if let Some(ci) = cell_inputs.get_mut(&cell_of(seat)) {
                ci.set_view_lag(seat, lag);
            }
        }

        let mut universe_actions: Vec<(Seat, Action)> = Vec::new();
        for (seat, act) in input.actions() {
            let seat_cell = cell_of(*seat);
            let route = act.route(seat_cell, &|id| self.entity_cell(id));
            let is_of_host = matches!(act.bare(), Action::Host(_));
            let is_universe = matches!(route, ActionRoute::Universe);
            if gone_seats.contains(seat) && !is_universe && !is_of_host {
                continue;
            }
            if let Action::EnterSeat { vehicle, seat: nth } = act.bare()
                && seats.answered.contains(&(*seat, *vehicle, *nth))
            {
                continue;
            }
            match route {
                ActionRoute::Universe => universe_actions.push((*seat, act.clone())),
                ActionRoute::TargetCell(target_cell) => {
                    if let Some(ci) = cell_inputs.get_mut(&target_cell) {
                        ci.act(*seat, act.bare().clone());
                    }
                }
                ActionRoute::SeatCell => {
                    if let Some(ci) = cell_inputs.get_mut(&seat_cell) {
                        ci.act(*seat, act.bare().clone());
                    }
                }
            }
        }

        // Evaluate Step 1 universe pause decision ONCE (`B1` / `S12`).
        let mut journeys: Vec<(Seat, TravelOrder)> = Vec::new();
        let mut orders: Vec<(Seat, Action)> = Vec::new();
        for (seat, act) in &universe_actions {
            match act.bare() {
                Action::Break => {
                    if self.campaign.paused_by.is_none() {
                        self.campaign.paused_by = Some(*seat);
                    }
                }
                Action::Resume => {
                    self.campaign.paused_by = None;
                    self.campaign.mod_pause = None;
                }
                // The companions follow the first player, so nobody else turns this on or off.
                Action::Solo(on) if *seat == crate::world::LEADER_SEAT => {
                    self.campaign.scripts.party.solo = *on;
                }
                Action::CellReady { cell, ready } => self.note_ready(*seat, *cell, *ready),
                Action::OrderTravel(order) => journeys.push((*seat, *order)),
                order @ (Action::AnswerTrade { .. }
                | Action::SkipTime { .. }
                | Action::AnswerAgreement { .. }
                | Action::GiveUp) => {
                    orders.push((*seat, order.clone()));
                }
                _ => {
                    // Forward remaining universe actions to primary cell's Step 2. A
                    // universe that brings players to other areas has them everywhere, so the
                    // cell of the player who acts gets it. A cheat is for the character of the
                    // player who asks, which can have flown away from the first cell.
                    let to = match self.moves_players || matches!(act.bare(), Action::Cheat(_)) {
                        true => cell_of(*seat),
                        false => self.primary_cell,
                    };
                    if let Some(ci) = cell_inputs.get_mut(&to) {
                        ci.act(*seat, act.clone());
                    }
                }
            }
        }

        // Evaluate universe-wide defeat (`H5` / `S11`) and build frozen `PartyFacts`.
        let mut any_in_combat = false;
        let mut entities = BTreeMap::new();
        for (&cid, cell) in &mut self.cells {
            let to_root =
                frame_xform(&self.frames, cid, CellId::ROOT).unwrap_or(RigidXform::IDENTITY);
            if cell.peek().resource::<sim_world::mod_state::InCombat>().0 {
                any_in_combat = true;
            }
            collect_everybody_in(cell, to_root, &mut entities);
        }
        let switches = self.campaign.pending_mode_switch.is_some()
            || (universe_actions.iter()).any(|(_, act)| matches!(act, Action::SetModMode { .. }));
        let mut blocks = |cell: &mut CellWorld| is_switch_blocked(cell.peek());
        let mut party = PartyFacts {
            several_cells: true,
            mode_switch_waits: switches && self.cells.values_mut().any(&mut blocks),
            seat_cells: self.index.seats.clone(),
            commands: input.iter().map(|(seat, _)| seat).collect(),
            any_in_combat,
            goes_with: self.groups_of(&entities),
            entities,
            ..Default::default()
        };
        party.leader = (party.entities.values())
            .find(|entry| entry.seat == Some(Seat(0)))
            .map(|entry| (entry.id, entry.cell));

        // Universe-wide party defeat (`H5` / `S11`): defeated ONLY when EVERY party
        // member across ALL active cells is downed/dead!
        let mut bodies = (party.entities.values())
            .filter(|entry| entry.in_party)
            .peekable();
        // A project can want something else than a lost game (`world::falls::defeat`).
        let mut worlds = self.cells.values();
        let can_lose = worlds.next().is_none_or(|cell| {
            let session = cell.sim().hooks().session;
            session.defeat == sim_core::campaign::DefeatRule::LoadSave
        });
        let universe_defeated =
            can_lose && bodies.peek().is_some() && bodies.all(|body| !body.alive || body.downed);
        if universe_defeated {
            if self.campaign.lost.is_none() {
                self.campaign.lost = Some(self.campaign.clock.time_ms);
            }
        } else {
            self.campaign.lost = None;
        }

        // A mod's pause names a seat too. `mod_pause` only says whose it is.
        let universe_paused = self.campaign.paused_by.is_some();
        party.universe_paused = universe_paused;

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
        let neighbors = self.build_portal_neighbor_views();
        let never_stop = (self.frames.values())
            .filter(|frame| frame.time == TimeRule::Shared)
            .map(|frame| frame.id)
            .collect();
        let plan = Arc::new(TickPlan {
            tick,
            msec: effective_msec,
            reason,
            time_ms: next_time_ms,
            paused_by: self.campaign.paused_by,
            mod_pause: self.campaign.mod_pause,
            solo: self.campaign.scripts.party.solo,
            lost: self.campaign.lost,
            never_stop,
            held,
            party: Arc::new(party),
            neighbors,
            inputs: cell_inputs,
            physics: (self.frames.values())
                .map(|frame| (frame.id, CellPhysics::of(frame)))
                .collect(),
            insides: Insides::new(self.ships_with_insides(), self.decks_walked_in()),
            decks: self.decks().into_keys().collect(),
            repairs: FromInside::new(self.repairs_inside(input)),
            places: self.places_for_mods(),
            late: (self.waits.late.iter())
                .map(|(_, cell)| (*cell, Late(self.late_in(*cell))))
                .collect(),
            own_ships: self.ships_for_scripts(),
        });
        if let Some(applied) = &mut self.applied {
            plan.settle(Arc::make_mut(applied));
        }

        let movements = anchor::movements(&self.frames, &mut self.cells);

        // =====================================================================
        // STEP 2: Step active CellWorlds (side by side, or in reversed test order)
        // =====================================================================
        let take_snapshot = !reverse_step2_order && self.pool.is_parallel(self.cells.len());
        let step_one = {
            let (plan, first) = (Arc::clone(&plan), cell_ids[0]);
            let applied = self.applied.clone();
            move |cell: &mut CellWorld| {
                // The first cell has nothing to do again, because none is merged
                // before it.
                cell.note_before((cell.cell_id() != first).then_some(tick));
                plan.step(cell);
                let changes = (applied.as_ref()).map(|base| Changes::of(base, cell.peek()));
                if take_snapshot {
                    let _ = cell.shared_snapshot();
                }
                changes
            }
        };
        let stepped: BTreeMap<CellId, Option<Changes>> = if reverse_step2_order {
            let backwards = self.cells.iter_mut().rev();
            backwards.map(|(id, cell)| (*id, step_one(cell))).collect()
        } else {
            self.pool.each(&mut self.cells, step_one)
        };
        let waiting = (stepped.into_iter())
            .filter_map(|(id, changes)| Some((id, changes?)))
            .collect();

        // =====================================================================
        // STEP 3: Merge campaign changes & drain CampaignIntents by (CellId, seq)
        // =====================================================================
        self.merge(Some(&plan), waiting);
        self.gather_events();
        self.obey_for_campaign(&orders);
        self.run_mod_systems();
        self.number_new_parts();
        // The ships have flown on, and the cells inside them follow before
        // anybody goes through a portal.
        self.follow_anchors();
        if effective_msec > 0 {
            let seconds = effective_msec as f32 / 1_000.0;
            anchor::note_forces(&mut self.frames, &mut self.cells, &movements, seconds);
        }
        let joined = self.joined_crafts();
        self.dock_doors(&joined);
        self.board(&joined);
        self.let_down_ramps();

        // =====================================================================
        // STEP 4: Deterministic Entity Crossings (Avatars, NPCs & Bolts, sorted)
        // =====================================================================
        let mut crossings = band_crossings;
        crossings.extend(self.sit_after_checks());
        crossings.extend(self.bring_back(&seats.seated));
        if !universe_paused {
            crossings.extend(self.collect_and_apply_crossings(&band_pinned));
            crossings.extend(self.change_modules());
        }
        crossings.extend(self.travel(&journeys));
        self.fly_traffic();
        if !universe_paused {
            crossings.extend(self.live_of_space());
        }
        self.last_crossings = crossings;

        // Sync universe-wide defeat post-step (`S11`) and take per-cell snapshots.
        self.update_entity_index();
        debug_assert_eq!(self.index, CellIndex::of(&mut self.cells));
        self.tell_of_journeys();
        let snapshots = if self.cells.values().any(CellWorld::changed) {
            self.pool.each(&mut self.cells, CellWorld::shared_snapshot)
        } else {
            self.cells
                .iter_mut()
                .map(|(&id, cell)| (id, cell.shared_snapshot()))
                .collect()
        };
        let hashes = UniverseHashes::multi_cell(self.universe_hash_prefix());
        UniverseStep {
            tick,
            time_ms: self.campaign.clock.time_ms,
            primary_cell: self.primary_cell,
            snapshots,
            crossings: self.last_crossings.clone(),
            leased,
            hashes,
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
            hp: i32,
            max_hp: i32,
            life: sim_world::combat::Life,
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
            let world = cell.peek();
            let level = Arc::new(world.resource::<CombatLevel>().clone());
            let door_states = {
                let mut dq = world.kept::<&Object>();
                static_lvl
                    .states(dq.iter(world).map(|o| (o.index, &o.state)))
                    .unwrap_or_else(Vec::new)
            };
            let now_ms = world.resource::<Clock>().time_ms;
            let book = Arc::clone(&world.resource::<RuleBookRes>().0);
            let mut entities = Vec::new();
            let mut q = world.kept::<Body<'static>>();
            for (id, avatar, player, fighting, sheet, object) in q.iter(world) {
                let sheet = sheet_of(sheet, object);
                let side = side_of(id.0, avatar, &fighting.0, &sheet);
                // The same health that a mod reads in the character's own cell.
                let sheet = sheet_now_with_rules(sheet, &fighting.0, now_ms, &book);
                entities.push(CachedSeamEntity {
                    id: id.0,
                    pos_dst: player.0.origin,
                    hp: fighting.0.hp,
                    max_hp: i32::from(sheet.max_hp) * 100,
                    life: fighting.0.life,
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

        let seams = |portal: &&Portal| portal.spec.open && portal.is_seamless();
        for portal in self.portals.iter().filter(seams) {
            let (one, other) = (portal.spec.cell_a, portal.spec.cell_b);
            for (src, dst) in [(one, other), (other, one)] {
                let (Some(dst_cache), Some(to_neighbor), Some(portal_entry_units)) = (
                    caches.get(&dst),
                    portal.way(&self.frames, src),
                    portal.middle(src),
                ) else {
                    continue;
                };
                let from_neighbor = to_neighbor.inverse();
                let seam_entities = dst_cache
                    .entities
                    .iter()
                    .map(|e| SeamEntityPose {
                        id: e.id,
                        cell: dst,
                        pos_in_observer_units: from_neighbor.apply_units(e.pos_dst),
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
                        portal_id: portal.spec.id,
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

    /// Starts sharing the campaign of the primary cell, as it is now, and the
    /// ids that this cell has not given out.
    fn begin_sharing(&mut self) {
        let Some(cell) = self.cells.get_mut(&self.primary_cell) else {
            return;
        };
        self.campaign = cell.extract_campaign();
        let mut ids = cell.sim().cell_ids();
        let next_order = self.campaign.scripts.next;
        if let Err(exhausted) = self.id_allocator.begin_sharing(&mut ids, next_order) {
            eprintln!("universe: {exhausted}");
        }
        cell.sim_mut().set_cell_ids(ids);
        let end = Some(self.ids_end());
        for cell in self.cells.values_mut() {
            cell.sim_mut().world.resource_mut::<NextId>().shared_end = end;
        }
        self.leave_cells_their_own();
        self.applied = Some(Arc::new(self.campaign.clone()));
    }

    /// The primary cell becomes a world alone, which keeps the campaign and
    /// numbers what it makes after everything any cell has made.
    fn end_sharing(&mut self) {
        self.merge_cells();
        self.applied = None;
        for cell in self.cells.values_mut() {
            let world = cell.peek();
            cell_index::stop_watching(world);
            // What the last tick told the cell about the others is over.
            world.insert_resource(UniversePartyView::default());
            world.insert_resource(PortalNeighborView::default());
        }
        let first_order = self.id_allocator.open_orders();
        let ids = self.id_allocator.end_sharing();
        let Some(cell) = self.cells.get_mut(&self.primary_cell) else {
            return;
        };
        cell.sim_mut().set_cell_ids(ids);
        let world = &mut cell.sim_mut().world;
        world.resource_mut::<NextId>().shared_end = None;
        let next = &mut world.resource_mut::<Scripts>().state.next;
        *next = first_order.unwrap_or(*next);
    }

    /// Takes out of the campaign what each cell keeps to itself.
    fn leave_cells_their_own(&mut self) {
        self.campaign.deferred_mod_events.clear();
        self.campaign.zero_dt = false;
    }

    /// Tells every cell which crews board each other's ships.
    pub(crate) fn set_boardings(&mut self, boardings: Vec<crate::module::Boarding>) {
        Arc::make_mut(&mut self.campaign.scripts.reputation).boardings = boardings;
        self.publish();
    }

    /// Puts the campaign into every cell.
    pub(crate) fn publish(&mut self) {
        let campaign = Arc::new(self.campaign.clone());
        self.applied = Some(Arc::clone(&campaign));
        self.pool.each(&mut self.cells, move |cell| {
            campaign_merge::publish(&campaign, &mut cell.sim_mut().world);
        });
    }

    /// Merges the cells ([`Self::merge`]) outside of a tick.
    pub(crate) fn merge_cells(&mut self) {
        let Some(applied) = self.applied.clone() else {
            return;
        };
        let cells = self.cells.iter_mut();
        let changes = cells.map(|(id, cell)| (*id, Changes::of(&applied, cell.peek())));
        let waiting = changes.collect();
        drop(applied);
        self.merge(None, waiting);
    }

    /// Merges what something outside of a tick changed in the cells, so that
    /// they all start the tick with the same campaign. A cell that does the tick
    /// again then loses none of it. What was queued waits for step 3.
    fn merge_outside_changes(&mut self) {
        let Some(applied) = &self.applied else {
            return;
        };
        if !self.cells.values().any(CellWorld::changed) {
            return;
        }
        let mut fold = campaign_merge::Fold::default();
        for cell in self.cells.values_mut() {
            let world = cell.peek();
            let queued = &world.resource::<CampaignOverlay>().intents;
            let named = campaign_merge::NamedGlobals::of(queued);
            fold.cell(applied, world, &named, &mut self.campaign);
        }
        if fold.changed {
            self.publish();
        }
    }

    /// Brings together what the cells changed of the campaign, applies the
    /// intents they queued, and puts the result into every cell. All of it goes
    /// in ascending `CellId` order (`B1` / `S1`), whatever order the cells
    /// stepped in.
    ///
    /// `waiting` is what each cell changed. `tick` is the tick that the cells just did. A cell that
    /// took what an earlier cell already took goes back and does the tick again with the campaign
    /// as it is by then.
    fn merge(&mut self, tick: Option<&TickPlan>, mut waiting: BTreeMap<CellId, Changes>) {
        let Some(applied) = self.applied.take() else {
            return;
        };
        let mut changed = false;
        let mut taken = Taken::default();
        let mut for_cells: Vec<(CellId, CampaignIntent)> = Vec::new();
        for cid in self.active_cell_ids() {
            // Most cells change nothing of the campaign in most ticks.
            if waiting.get(&cid).is_some_and(Changes::is_none) {
                waiting.remove(&cid);
                continue;
            }
            if tick.is_some()
                && let Some(changes) = waiting.get(&cid)
                && taken.again(changes, &applied, &self.cells[&cid], &self.campaign)
            {
                self.put_back(&mut waiting, &taken, &applied);
            }
            let cell = self.cells.get_mut(&cid).expect("an active cell");
            let mut redone = None;
            let changes = match (waiting.remove(&cid), tick) {
                (Some(changes), _) => changes,
                (None, Some(plan)) => {
                    let mut now = self.campaign.clone();
                    plan.settle(&mut now);
                    cell.go_on_with(&now);
                    plan.step(cell);
                    self.redone_ticks += 1;
                    let changes = Changes::of(&now, cell.peek());
                    redone = Some(now);
                    changes
                }
                (None, None) => unreachable!("only a tick puts a cell back"),
            };
            let base = redone.as_ref().unwrap_or(&applied);
            let mut fold = campaign_merge::Fold::default();
            let named = campaign_merge::NamedGlobals::of(&changes.intents);
            fold.cell(base, cell.peek(), &named, &mut self.campaign);
            campaign_merge::join_stacks(base, cell, &mut self.campaign);
            taken.note(&changes);
            changed |= fold.changed || !changes.intents.is_empty();
            for intent in changes.intents {
                let level = cell.sim().level();
                let left = campaign_merge::carry_out(intent, level, &mut self.campaign);
                for_cells.extend(left.map(|intent| (cid, intent)));
            }
        }
        if changed {
            self.publish();
        } else {
            self.applied = Some(applied);
        }
        // No cell does the tick again from here on.
        for (from, intent) in for_cells {
            self.carry_out_in_cells(from, intent);
        }
        self.end_what_leavers_do();
    }

    /// Carries out the orders of players and of the host that concern the whole campaign.
    fn obey_for_campaign(&mut self, orders: &[(Seat, Action)]) {
        for (seat, order) in orders {
            let home = match order {
                Action::AnswerTrade { number, .. } => self.home_of_held(*number),
                // Only the cell of a craft knows who sits in it. The player can be in the room of a
                // ship, which is another cell.
                Action::GiveUp => self.seat_cell(*seat).map(|own| {
                    let ship = self.decks().get(&own).copied();
                    let home = ship.and_then(|ship| self.entity_cell(ship));
                    home.unwrap_or(own)
                }),
                _ => None,
            };
            let home = home.filter(|cell| self.cells.contains_key(cell));
            if let Some(cell) = self.cells.get_mut(&home.unwrap_or(self.primary_cell)) {
                mod_campaign::obey(&mut cell.sim_mut().world, *seat, order);
                self.merge_outside_changes();
            }
        }
    }

    /// The trades of mods that wait for the project's approver (`crate::TradeDesk`).
    pub fn held_trades(&self) -> &BTreeMap<u64, crate::script::mods::HeldTrade> {
        &self.campaign.scripts.mods.trades
    }

    /// The cell in which the trade `number` is answered that waits for the approver.
    fn home_of_held(&self, number: u64) -> Option<CellId> {
        let held = self.campaign.scripts.mods.trades.get(&number)?;
        self.home_of_trade(&held.trade)
    }

    /// The cell in which a trade is carried out. What a creature or a store has is in its own
    /// cell. The party is everywhere.
    fn home_of_trade(&self, trade: &sim_core::campaign::Trade) -> Option<CellId> {
        let holders = (trade.legs.iter())
            .flat_map(|leg| [leg.from, leg.to])
            .filter_map(|owner| match owner {
                Some(Owner::Holder(who)) => Some(who),
                Some(Owner::Character(who)) => who.entity(),
                _ => None,
            });
        let is_party = |who: &SimId| {
            let cell = (self.entity_cell(*who)).and_then(|cell| self.cells.get(&cell));
            cell.is_some_and(|cell| mod_campaign::is_party(&cell.sim().world, *who))
        };
        let others = holders.filter(|who| !is_party(who));
        (others.chain([trade.actor])).find_map(|who| self.entity_cell(who))
    }

    /// Runs the systems of mods for the whole universe, and refuses the trades that waited too
    /// long. The primary cell stands for the universe, because every cell has the campaign.
    fn run_mod_systems(&mut self) {
        let primary = self.primary_cell;
        let Some(cell) = self.cells.get(&primary) else {
            return;
        };
        let world = &cell.sim().world;
        let has_systems = !world.resource::<crate::hooks::Hooks>().systems.is_empty();
        if self.campaign.clock.msec > 0 && has_systems {
            let is_talk = (self.cells.values())
                .all(|cell| crate::world::mod_systems::is_held(&cell.sim().world));
            let mut cells: Vec<(CellId, &mut CellWorld)> = Vec::new();
            cells.extend(self.cells.iter_mut().map(|(id, cell)| (*id, cell)));
            let at = cells.iter().position(|(id, _)| *id == primary);
            let (_, cell) = cells.swap_remove(at.expect("the primary cell is active"));
            cells.sort_unstable_by_key(|(id, _)| *id);
            let rows = |cell: &CellWorld| {
                let tables = cell.sim().world.resource::<ModComponentTables>();
                (tables.all_peers_generation(), tables.authority_generation())
            };
            let before: Vec<_> = cells.iter().map(|(_, cell)| rows(cell)).collect();
            let world = &mut cell.sim_mut().world;
            let mut others: Vec<_> = cells.iter_mut().map(|(_, cell)| cell.peek()).collect();
            let has_run = crate::world::mod_systems::run(world, &mut others, is_talk);
            for ((_, cell), before) in cells.iter_mut().zip(before) {
                // The last snapshot of the area does not have the rows that a system changed.
                if rows(cell) != before {
                    cell.sim_mut();
                }
            }
            if has_run {
                let requests = &mut world.resource_mut::<ModRequests>().0;
                let requests = std::mem::take(requests);
                self.merge_outside_changes();
                for request in requests {
                    self.carry_out_for_mod(request);
                }
            }
        }
        if let Some(cell) = self.cells.get_mut(&primary)
            && mod_factions::is_due(&cell.sim().world)
        {
            mod_factions::keep_up(&mut cell.sim_mut().world);
            self.merge_outside_changes();
        }
        let late = (self.cells.get(&primary))
            .map_or_else(Vec::new, |cell| mod_campaign::late(&cell.sim().world));
        for number in late {
            // The money of a creature goes back to its purse, which only its own cell has.
            let home = self.home_of_held(number);
            let home = home.filter(|cell| self.cells.contains_key(cell));
            if let Some(cell) = self.cells.get_mut(&home.unwrap_or(primary)) {
                mod_campaign::refuse_late(&mut cell.sim_mut().world, number);
                self.merge_outside_changes();
            }
        }
    }

    /// Carries out a change that a mod asked for, in the cell of the character or the thing that
    /// it concerns. The others get the campaign with it at once, so that the next change starts
    /// from there.
    fn carry_out_for_mod(&mut self, request: ModRequest) {
        let home = match &request.request {
            Request::Trade(trade) => self.home_of_trade(trade),
            Request::Stock { store: who, .. }
            | Request::Encounter { near: who, .. }
            | Request::Despawn { creature: who } => self.entity_cell(*who),
            Request::Craft(request) => self.entity_cell(request.about()),
            Request::Faction(request) => request.who().and_then(|who| self.entity_cell(who)),
            Request::Interact(request) => self.entity_cell(request.who()),
            Request::Screen(request) => self.entity_cell(request.who()),
            Request::SkipTime { .. } | Request::Quest { .. } => None,
        };
        let home = home.filter(|cell| self.cells.contains_key(cell));
        let home = home.unwrap_or(match self.cells.contains_key(&request.cell) {
            true => request.cell,
            false => self.primary_cell,
        });
        if let Request::Craft(CraftRequest::Travel { craft, journey }) = request.request {
            let refused = self.travel_for_mod(home, craft, journey).err();
            if let (Some(why), Some(cell)) = (refused, self.cells.get_mut(&home)) {
                mod_campaign::refuse_journey(&mut cell.sim_mut().world, &request, why);
            }
            return;
        }
        // A craft is no part of the campaign that the cells share. Which mod made it is one.
        let is_shared = match &request.request {
            Request::Craft(craft) => {
                matches!(
                    craft,
                    CraftRequest::Create(_)
                        | CraftRequest::CreateObject(_)
                        | CraftRequest::Remove { .. }
                )
            }
            _ => true,
        };
        let mut others: Vec<(CellId, &mut CellWorld)> = Vec::new();
        others.extend(self.cells.iter_mut().map(|(id, cell)| (*id, cell)));
        others.sort_unstable_by_key(|(id, _)| *id);
        let Some(at) = others.iter().position(|(id, _)| *id == home) else {
            return;
        };
        let (_, cell) = others.remove(at);
        let others: Vec<_> = others.iter().map(|(_, cell)| &cell.sim().world).collect();
        mod_campaign::carry_out_among(&mut cell.sim_mut().world, &others, request);
        if is_shared {
            self.merge_outside_changes();
        }
    }

    /// Gives the parts of vehicles that came into the game in this tick their
    /// permanent numbers. The cells cannot do that themselves, because two of
    /// them would give out the same number. The order of the numbers follows
    /// from the cells and the vehicles alone.
    fn number_new_parts(&mut self) {
        let is_new = |part: &FittedPart| part.instance == PartInstanceId::default();
        for cell in self.cells.values_mut() {
            // Most of the time no part is new, and the snapshot of the cell stays as it is.
            let world = cell.peek();
            let mut crafts = world.kept::<&CraftSystems>();
            if !(crafts.iter(world)).any(|systems| systems.parts.iter().any(is_new)) {
                continue;
            }
            let world = &mut cell.sim_mut().world;
            let mut crafts = world.kept::<(&sim_world::Id, &mut CraftSystems)>();
            let mut new: Vec<_> = (crafts.iter_mut(world))
                .filter(|(_, systems)| systems.parts.iter().any(is_new))
                .collect();
            new.sort_unstable_by_key(|(id, _)| id.0);
            for (_, systems) in &mut new {
                for part in systems.parts.iter_mut().filter(|part| is_new(part)) {
                    if let Some(number) = self.id_allocator.name_thing() {
                        part.instance = number.into();
                    }
                }
            }
        }
    }

    /// Puts back every cell of `waiting` that took what `taken` has, side by
    /// side, because that takes longer than a tick. Such a cell leaves `waiting`
    /// and does the tick again when its turn comes. A cell before it may have
    /// returned what it needs by then. It does the tick again all the same, so
    /// the result does not depend on the threads.
    fn put_back(
        &mut self,
        waiting: &mut BTreeMap<CellId, Changes>,
        taken: &Taken,
        applied: &Arc<CampaignState>,
    ) {
        let again: BTreeSet<CellId> = (waiting.iter())
            .filter(|(cid, changes)| {
                let cell = &self.cells[cid];
                cell.can_go_back() && taken.again(changes, applied, cell, &self.campaign)
            })
            .map(|(cid, _)| *cid)
            .collect();
        waiting.retain(|cid, _| !again.contains(cid));
        let had = Arc::clone(applied);
        self.pool.each(&mut self.cells, move |cell| {
            if again.contains(&cell.cell_id()) {
                cell.go_back(&had);
            }
        });
    }

    /// Ends the conversations, the trades and the pazaak matches of those who
    /// wait for another module (`M4-14`). Each match returns its wager to the
    /// party. The other cells play on.
    fn end_what_leavers_do(&mut self) {
        let transitions = &self.transitions;
        let whole = || {
            let all = transitions.iter().zip(&self.leavers);
            all.filter(|(_, own)| own.seats.is_none()).map(|(t, _)| t)
        };
        let leaves = |cell: CellId| whole().any(|t| t.cell.is_none_or(|c| c == cell));
        let mut anybody = false;
        for (_, cell) in self.cells.iter_mut().filter(|(cell, _)| leaves(**cell)) {
            anybody = true;
            let world = &mut cell.sim_mut().world;
            // H3: clear area-lifetime rows (including Classic RTwP `COMP_PARTY`).
            world.resource_mut::<ModComponentTables>().drop_area_rows();
            let state = &mut world.resource_mut::<Scripts>().state;
            state.talk.conversations.clear();
            state.trades.clear();
            state.quotes.clear();
            state.leave_matches();
            let mut hold = world.resource_mut::<sim_world::ConversationHold>();
            hold.speakers.clear();
        }
        anybody |= self.end_what_groups_do();
        if anybody {
            self.merge_outside_changes();
        }
    }

    /// Does what cell `from` asked other cells or the universe for
    /// (`campaign_merge::carry_out` does the rest).
    fn carry_out_in_cells(&mut self, from: CellId, intent: CampaignIntent) {
        match intent {
            CampaignIntent::EmitModEvent(event) => {
                // An event is heard once, in the cell it happened in.
                let home = (self.cells.contains_key(&event.cell)).then_some(event.cell);
                if let Some(cell) = self.cells.get_mut(&home.unwrap_or(from)) {
                    let world = &mut cell.sim_mut().world;
                    world.resource_mut::<DeferredModEvents>().0.push(event);
                }
            }
            CampaignIntent::ModRequest(request) => self.carry_out_for_mod(request),
            CampaignIntent::CrossCellRangedEffect {
                target_cell,
                attacker,
                target,
                damage,
                knockdown_ms,
                ..
            } => {
                if let Some(cell) = self.cells.get_mut(&target_cell) {
                    strike_across(cell, (attacker, target), damage, knockdown_ms);
                }
            }
            CampaignIntent::GameComponentWrite {
                mod_id,
                component_id,
                entity,
                bytes,
            } => {
                self.write_component(from, &(mod_id, component_id), entity, bytes.as_deref());
            }
            CampaignIntent::RequestStartNewModule { module, entry } => {
                let caller = self.script_caller(from);
                self.ask_for_module(from, caller, module, entry.unwrap_or(String::new()));
            }
            other => debug_assert!(false, "{other:?} concerns the campaign"),
        }
    }

    /// Writes one mod component row that cell `from` asked for: of a component
    /// that lasts the whole game in every cell, of any other in the cell that
    /// `entity` is in.
    fn write_component(
        &mut self,
        from: CellId,
        (mod_id, component_id): &(String, String),
        entity: SimId,
        bytes: Option<&[u8]>,
    ) {
        let home = self.entity_cell(entity).unwrap_or(from);
        for (&cid, cell) in &mut self.cells {
            let mut tables = cell.sim_mut().world.resource_mut::<ModComponentTables>();
            let descriptors = tables.descriptors();
            let Some(table) = descriptors
                .iter()
                .position(|d| d.mod_id == *mod_id && d.component_id == *component_id)
            else {
                continue;
            };
            let shared = tables.lifetime(table) == ComponentLifetime::Game;
            if shared || cid == home {
                match bytes {
                    Some(bytes) => tables.set_slice(table, entity, bytes),
                    None => tables.remove(table, entity),
                }
            }
            if shared {
                let (all, authority) = tables.to_game_sections();
                let applied = self.applied.as_mut().map(Arc::make_mut);
                for campaign in [Some(&mut self.campaign), applied] {
                    let Some(campaign) = campaign else { continue };
                    campaign.game_components_all = SharedSections::from_vec(all.clone());
                    campaign.game_components_authority =
                        SharedSections::from_vec(authority.clone());
                }
            }
        }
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
        let waits = self.waits.clone();
        let mut to_migrate: Vec<CrossingEntry> = Vec::new();
        let mut pinned: BTreeSet<SimId> = BTreeSet::new();
        // Who waits is looked up when somebody is near a doorway, and again
        // after somebody went to another cell.
        let mut waiting: Option<Option<Waiting>> = None;

        for portal in &portals {
            let spec = &portal.spec;
            let owner = spec.band_owner();
            let is_passable = spec.open && portal.is_seamless();
            let Some(other) = portal.other_side(owner).filter(|_| is_passable) else {
                continue;
            };
            // Most of the time nobody is near the doorway, and nothing more has
            // to be looked at.
            let is_near = self.cells.get_mut(&other).is_some_and(|cell| {
                let world = cell.peek();
                let mut q = world.kept_filtered::<(&Player, &Fighting), Without<Attached>>();
                (q.iter(world)).any(|(p, f)| f.0.alive() && portal.in_seam_band(other, p.0.origin))
            });
            if !is_near {
                continue;
            }
            let Some(cell) = self.cells.get_mut(&owner) else {
                continue;
            };
            let Some(band) = Band::in_cell(portal, &self.frames, cell, now_ms) else {
                continue;
            };
            let mut candidates: Vec<SimId> = Vec::new();
            let mut lock_pairs: Vec<(SimId, SimId)> = Vec::new();
            let mut staying: BTreeSet<SimId> = BTreeSet::new();
            // A ship in front of its own inside, and whoever has no room behind an opening.
            let mut refused: BTreeSet<SimId> = BTreeSet::new();
            let waiting_now = waiting.get_or_insert_with(|| Waiting::of(&waits, &mut self.cells));
            {
                let world = self.cells.get_mut(&other).unwrap().peek();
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
                let mut q = world.kept_filtered::<Body<'static>, Without<Attached>>();
                let scripts = &world.resource::<Scripts>().state;
                for body in q.iter(world) {
                    let (id, _, _, f, _, object) = body;
                    let facts = object.and_then(|object| object.facts.as_deref());
                    let waits = |all: &Waiting| all.stays(id.0, f.0.mind.leader, other, owner);
                    if scripts.spawn_script_waits(id.0.0, facts)
                        || waiting_now.as_ref().is_some_and(waits)
                    {
                        staying.insert(id.0);
                    }
                    if !anchor::lets_in(&self.frames, id.0, owner) {
                        refused.insert(id.0);
                    }
                    if active_leaps.contains(&id.0.0) || active_links.contains(&id.0.0) {
                        continue;
                    }
                    if band.takes(Combatant::of_body(body)) {
                        candidates.push(id.0);
                        // H2: keep saber-lock and grapple pairs together!
                        lock_pairs.extend(locked_with(&f.0).map(|partner| (id.0, partner)));
                    }
                }
            }
            for (_, partner) in &lock_pairs {
                if self.entity_cell(*partner) == Some(other) && !candidates.contains(partner) {
                    candidates.push(*partner);
                }
            }
            candidates.sort();
            let mut ways: BTreeMap<SimId, RigidXform> = BTreeMap::new();
            if let Some(way) = portal.own_way(other) {
                ways = self.ways_with_room((other, owner), way, &candidates);
                refused.extend(candidates.iter().filter(|who| !ways.contains_key(who)));
            }
            with_partners(&mut staying, &lock_pairs);
            with_partners(&mut refused, &lock_pairs);
            for sim_id in candidates {
                // It is not pinned, because it can go through another doorway.
                if refused.contains(&sim_id) {
                    continue;
                }
                if staying.contains(&sim_id) {
                    pinned.insert(sim_id);
                    continue;
                }
                let way = ways.get(&sim_id).copied();
                if self.rehome_entity_along(sim_id, (other, owner), way) {
                    waiting = None;
                    pinned.insert(sim_id);
                    to_migrate.push(CrossingEntry {
                        target_cell: owner,
                        source_cell: other,
                        sim_id,
                        portal_id: spec.id,
                    });
                }
            }
        }
        to_migrate.sort();
        (to_migrate, pinned)
    }

    /// Full `rehome(sim_id, src, dst)` contract (`B2`, `H10`, `S2`, `S16`):
    /// migrates ANY entity (Avatar, non-avatar `Object` NPC, `Bolt`, `Placed`, etc.)
    /// along with its `Module::instances` registration, what the scripts keep of
    /// it (`Baggage`), its `ModNavGoals`, its 64-tick `History`, and its non-`Game`
    /// `ModComponentTables` rows, leaving 0 orphaned rows in `src`. Every place
    /// it keeps is moved into the frame of `dst`. Its velocity through the
    /// universe stays the same, also when one of the cells moves.
    ///
    /// All who are attached to it go along, or nobody goes. What is attached to
    /// something else goes only together with that.
    pub fn rehome_entity(&mut self, sim_id: SimId, src_id: CellId, dst_id: CellId) -> bool {
        self.rehome_entity_along(sim_id, (src_id, dst_id), None)
    }

    /// The same along `way`, which an opening says ([`Portal::own_way`]). Without one the frames
    /// of the two cells say how the entity goes.
    fn rehome_entity_along(
        &mut self,
        sim_id: SimId,
        (src_id, dst_id): (CellId, CellId),
        way: Option<RigidXform>,
    ) -> bool {
        !self.is_attached(sim_id, src_id) && self.rehome_anchor_too(sim_id, (src_id, dst_id), way)
    }

    /// Moves `sim_id` alone ([`Self::rehome_entity`]).
    pub(crate) fn rehome_one(&mut self, sim_id: SimId, src_id: CellId, dst_id: CellId) -> bool {
        self.rehome_along(sim_id, (src_id, dst_id), None)
    }

    /// The same along the way of an opening, if there is one. Its two sides do not move against
    /// each other, so whoever goes through has the same speed on both.
    pub(crate) fn rehome_along(
        &mut self,
        sim_id: SimId,
        (src_id, dst_id): (CellId, CellId),
        opening: Option<RigidXform>,
    ) -> bool {
        if src_id == dst_id {
            return false;
        }
        let Some(way) = opening.or_else(|| frame_xform(&self.frames, src_id, dst_id)) else {
            return false;
        };
        let Some(dst) = self.cells.get(&dst_id) else {
            return false;
        };
        let room = &dst.sim().world.resource::<Module>().instances;
        if !self.cells.contains_key(&src_id) || !room.has_room_for(&[sim_id]) {
            return false;
        }
        let src = self.cells.get_mut(&src_id);
        let Some(at) = src.and_then(|cell| Some(cell.entity(sim_id)?.position)) else {
            return false;
        };
        let places = [(src_id, at), (dst_id, way.apply_metres(at))];
        let [src_moves, dst_moves] = places.map(|place| match opening {
            Some(_) => Moving::default(),
            None => anchor::moving(&self.frames, &mut self.cells, &self.index.entities, place),
        });

        let src = self.cells.get_mut(&src_id).unwrap().sim_mut();
        let Some(traveller) = Traveller::leave(src, sim_id, way) else {
            return false;
        };
        let gained = Moving {
            velocity: math::sub(way.turn(src_moves.velocity), dst_moves.velocity),
            spin: math::sub(way.turn(src_moves.spin), dst_moves.spin),
        };
        let now_ms = self.campaign.clock.time_ms;
        let dst = self.cells.get_mut(&dst_id).unwrap().sim_mut();
        traveller.arrive(dst, gained, now_ms);

        // At once, because it may go back before the next tick.
        self.update_entity_index();
        // The cells whose anchor it is are measured from `dst` now.
        self.follow_anchors();
        true
    }

    /// Puts the origin of every cell that follows an entity where that entity
    /// is now.
    pub(crate) fn follow_anchors(&mut self) {
        let (cells, homes) = (&mut self.cells, &self.index.entities);
        let rooms = &self.space.rooms;
        anchor::follow(&mut self.frames, &mut self.portals, cells, homes, rooms);
    }

    /// What a tick of `seconds` does with the frames of the cells, and the search for those
    /// who go through a doorway. A measurement calls it without the rest of the tick.
    #[cfg(feature = "probes")]
    pub fn frame_work(&mut self, seconds: f32) {
        let movements = anchor::movements(&self.frames, &mut self.cells);
        self.follow_anchors();
        anchor::note_forces(&mut self.frames, &mut self.cells, &movements, seconds);
        self.collect_and_apply_crossings(&BTreeSet::new());
    }

    /// Detects Avatars, mobile NPCs (`Player`), & Bolts crossing open `PortalSpec`
    /// boundaries and migrates them deterministically in sorted
    /// `(target_cell, source_cell, sim_id)` order (`S2`, `S3`, `S10`, `B5`).
    fn collect_and_apply_crossings(&mut self, band_pinned: &BTreeSet<SimId>) -> Vec<CrossingEntry> {
        if self.portals.is_empty() || self.cells.len() < 2 {
            return Vec::new();
        }
        let mut candidates: Vec<Candidate> = Vec::new();
        let active_set: BTreeSet<CellId> = self.cells.keys().copied().collect();
        let waiting = Waiting::of(&self.waits, &mut self.cells);
        let speeds = anchor::speeds(&self.frames, &mut self.cells);

        for (&src_cell, cell) in &mut self.cells {
            let riders = Riders::of(cell);
            let world = cell.peek();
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

            let mut q = world.kept::<(
                &Id,
                Option<&Object>,
                Option<&Player>,
                Option<&Fighting>,
                Option<&Bolt>,
                Option<&CraftBody>,
                Has<Attached>,
            )>();
            let scripts = &world.resource::<Scripts>().state;
            for (id, object, player, fighting, bolt, craft, is_attached) in q.iter(world) {
                // It goes along with what it is attached to.
                if is_attached {
                    continue;
                }
                let pos_units = if let Some(p) = player {
                    if active_leaps.contains(&id.0.0) || active_links.contains(&id.0.0) {
                        continue;
                    }
                    p.0.origin
                } else if let Some(b) = bolt {
                    b.0.at(now_ms)
                } else if let Some(craft) = craft {
                    math::scale(craft.body.pos.metres_f32(), 1.0 / UNIT)
                } else {
                    continue;
                };
                let fighter = fighting.map(|fighting| &fighting.0);
                let mut has_way = false;
                for portal in &self.portals {
                    if !lets_over(portal, player.is_some(), craft.is_some()) {
                        continue;
                    }
                    let reached = portal.crossing_target(src_cell, pos_units);
                    let is_past = reached.is_none();
                    let passed = || portal.passed(&self.frames, src_cell, pos_units);
                    if let Some(dst_cell) = reached.or_else(passed)
                        && active_set.contains(&dst_cell)
                        && (craft.is_none() || !is_measured_from(&self.frames, dst_cell, &[id.0]))
                    {
                        // Nobody goes into the ship that they are, or that they
                        // are locked together with. They can go through another
                        // doorway. In their own one they are in the way of shots,
                        // but not behind it, where all shots would fly to them.
                        let is_ship = with_locked(id.0, fighter)
                            .any(|one| !anchor::lets_in(&self.frames, one, dst_cell));
                        let is_skipped = if is_ship { is_past } else { has_way };
                        if is_skipped {
                            continue;
                        }
                        has_way |= !is_ship;
                        let waits = |id, leader| {
                            let waiting = waiting.as_ref();
                            waiting.is_some_and(|all| all.stays(id, leader, src_cell, dst_cell))
                        };
                        let leader = fighter.and_then(|fighter| fighter.mind.leader);
                        let mut partners = fighter.into_iter().flat_map(locked_with);
                        let facts = object.and_then(|object| object.facts.as_deref());
                        candidates.push(Candidate {
                            entry: CrossingEntry {
                                target_cell: dst_cell,
                                source_cell: src_cell,
                                sim_id: id.0,
                                portal_id: portal.spec.id,
                            },
                            at: pos_units,
                            is_past,
                            stays: band_pinned.contains(&id.0)
                                || scripts.spawn_script_waits(id.0.0, facts)
                                || is_ship
                                || waits(id.0, leader)
                                || (riders.with(id.0).into_iter())
                                    .any(|(rider, leader)| waits(rider, leader))
                                || partners.any(|partner| waits(partner, None)),
                            flies: bolt.map(|bolt| {
                                let velocity = bolt.0.velocity_at(now_ms);
                                let door = speeds.get(&[src_cell, dst_cell]);
                                door.map_or(velocity, |door| {
                                    math::sub(velocity, door.at_units(pos_units))
                                })
                            }),
                        });
                    }
                }
            }
        }

        let cur_tick = self.campaign.clock.tick;
        self.crossing_cooldown.retain(|_, until| cur_tick < *until);
        let crossings = self.who_goes(candidates);
        let mut applied = Vec::with_capacity(crossings.len());
        for entry in crossings {
            // M7 (Opus review): 4-tick per-entity crossing cooldown prevents bounce-back!
            if self.crossing_cooldown.contains_key(&entry.sim_id) {
                continue;
            }
            // Of two ships that go into each other, the first one took the inside
            // of the other along.
            if self.goes_into_itself(&entry) {
                continue;
            }
            let went = if is_ramp(entry.portal_id) {
                self.walk_over(&entry)
            } else if self.leads_through_gate(entry.portal_id) {
                self.go_through_gate(&entry)
            } else {
                self.rehome_with_riders(entry.sim_id, entry.source_cell, entry.target_cell)
            };
            for sim_id in went {
                self.crossing_cooldown
                    .insert(sim_id, cur_tick.saturating_add(4));
                applied.push(CrossingEntry { sim_id, ..entry });
            }
        }
        applied.sort();
        applied
    }

    /// Whether the cell of `entry` moves with whoever goes there, or with
    /// somebody who is locked together with them.
    fn goes_into_itself(&mut self, entry: &CrossingEntry) -> bool {
        let source = self.cells.get_mut(&entry.source_cell);
        let state = source.and_then(|cell| cell.entity(entry.sim_id));
        let fighter = state.as_ref().and_then(|state| state.fighter.as_ref());
        with_locked(entry.sim_id, fighter)
            .any(|one| !anchor::lets_in(&self.frames, one, entry.target_cell))
    }

    fn universe_hash_prefix(&self) -> Arc<[u8]> {
        let mut facts = Writer::default();
        facts.bytes(b"kjk-universe-hash-v5\0");
        facts.u64(self.campaign.clock.tick);
        facts.u64(self.campaign.clock.time_ms);
        facts.bytes(&self.campaign.scripts.gold.to_le_bytes());
        facts.u8(u8::from(self.campaign.paused_by.is_some()));
        // M12 (Opus review): fold the stash digest, the ids leased and left, the
        // frames and the portals into the universe hash, so co-op peers see at once
        // when one of them differs.
        facts.bytes(&self.stashed_cells.universe_digest());
        // A game whose mods did nothing with the campaign has the hash from before they could.
        if !self.campaign.scripts.mods.is_blank() {
            self.campaign.scripts.mods.encode(&mut facts);
        }
        self.id_allocator.encode(&mut facts);
        for cell in self.cells.values() {
            cell.sim().cell_ids().encode(&mut facts);
        }
        facts.u32(self.crossing_cooldown.len() as u32);
        for (id, until) in &self.crossing_cooldown {
            facts.u32(id.0);
            facts.u64(*until);
        }
        facts.u32(self.frames.len() as u32);
        for frame in self.frames.values() {
            encode_cell_frame(frame, &mut facts);
        }
        facts.u32(self.portals.len() as u32);
        for portal in &self.portals {
            encode_portal(portal, &mut facts);
        }
        encode_transitions(
            (self.transition_rule, self.moves_players),
            &self.transitions,
            &self.leavers,
            &mut facts,
        );
        // A universe whose portals do not wait has the hash from before they
        // could.
        if self.waits.on {
            self.waits.encode(&mut facts);
        }
        // The same goes for one whose cells of open space do not live.
        if self.space.on {
            self.space.encode_facts(&mut facts);
        }
        Arc::from(facts.0)
    }
}
