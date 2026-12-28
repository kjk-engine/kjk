//! Multi-cell universe read views, per-cell `CampaignOverlay`, and ordered `CampaignIntent` op-log (`PR 4.1a` / `PR 4.1b`).
//!
//! Placed in `sim_world` (`H12`) so `combat_action`, `combat_rtwp`, and `sim`
//! can all read `UniversePartyView`, `PortalNeighborView`, and emit
//! `CampaignIntent`s with zero dependency cycles.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Deref;
use std::sync::Arc;

use bevy_ecs::prelude::Resource;
use sim_core::cold_cx::{DeferredModEvent, KvSync, KvValue};
use sim_core::{CellId, RigidXform, SimId};

use crate::combat::Life;
use crate::input::Seat;
use crate::level::CombatLevel;
use crate::object::Side;

/// Semantic campaign mutation emitted by a cell during Step 2 and merged by
/// `Universe` in Step 3 in canonical `(CellId, seq)` order (`B1` / `S1`).
#[derive(Debug, Clone, PartialEq)]
pub enum CampaignIntent {
    // --- NWScript globals ---
    SetGlobalNumber {
        name: String,
        value: i32,
    },
    /// Commutative delta (`IncrementGlobalNumber` across two cells composes cleanly!).
    AddGlobalNumber {
        name: String,
        delta: i32,
    },
    SetGlobalBool {
        name: String,
        value: bool,
    },
    SetGlobalString {
        name: String,
        value: String,
    },
    SetGlobalLocation {
        name: String,
        cell: CellId,
        pos: [f32; 3],
        facing: f32,
    },

    // --- Inventory / Goods ---
    GoldDelta(i32),
    ResourceDelta {
        components: i32,
        chemicals: i32,
    },
    SetCostMultiplier {
        base_item: u16,
        multiplier: f32,
    },
    MarkSeenTemplate(String),

    // --- Party / Story ---
    JournalUpdate {
        tag: String,
        state: i32,
    },
    XpAward {
        holder: u32,
        delta: i32,
    },
    AdjustReputation {
        source_faction: u8,
        target_faction: u8,
        delta: i32,
    },
    UnlockGalaxyPlanet {
        planet: u8,
        selectable: bool,
    },
    SetTransit {
        module: String,
        disabled: bool,
    },
    QueueMovie {
        resref: String,
        skippable: bool,
    },
    SetUnescapable {
        module: String,
        unescapable: bool,
    },
    MarkSpawned(String),
    SetCreditsStarted(bool),

    // --- Mod / Combat / Cross-Cell ---
    KvWrite {
        mod_id: String,
        sync: KvSync,
        key: String,
        value: Option<KvValue>,
    },
    GameComponentWrite {
        mod_id: String,
        component_id: String,
        entity: SimId,
        bytes: Option<Vec<u8>>,
    },
    EmitModEvent(DeferredModEvent),
    /// A change of the campaign that a mod asked for. The universe carries it out after the
    /// cells of the tick, one after the other.
    ModRequest(sim_core::campaign::ModRequest),
    RequestPauseNextTick {
        by: Option<Seat>,
        pause: bool,
    },
    /// Cross-seam ranged impact (grenade blast, Force Lightning/Drain, RTwP ranged shot)
    /// resolved deterministically in Step 3 onto the target entity's active cell (`H4` / `H9`).
    CrossCellRangedEffect {
        source_cell: CellId,
        target_cell: CellId,
        attacker: SimId,
        target: SimId,
        damage: i32,
        spell_row: Option<u16>,
        knockdown_ms: u64,
    },
    /// Requests a universe-wide `StartNewModule` transition barrier at Step 5.
    RequestStartNewModule {
        module: String,
        entry: Option<String>,
    },
}

/// Per-cell read-through write overlay active during Step 2 (`B1` / `S1`).
///
/// Any script or system that mutates campaign state during Step 2 updates this
/// overlay AND appends the corresponding [`CampaignIntent`] to `intents`, so
/// subsequent reads in the same cell immediately observe their own write while
/// Step 3 merges all active cells' logs deterministically in `(CellId, seq)` order!
#[derive(Resource, Debug, Clone, Default)]
pub struct CampaignOverlay {
    pub numbers: BTreeMap<String, i32>,
    pub number_deltas: BTreeMap<String, i32>,
    pub booleans: BTreeMap<String, bool>,
    pub strings: BTreeMap<String, String>,
    pub gold_delta: i32,
    pub components_delta: i32,
    pub chemicals_delta: i32,
    pub intents: Vec<CampaignIntent>,
}

impl CampaignOverlay {
    pub fn clear(&mut self) {
        self.numbers.clear();
        self.number_deltas.clear();
        self.booleans.clear();
        self.strings.clear();
        self.gold_delta = 0;
        self.components_delta = 0;
        self.chemicals_delta = 0;
        self.intents.clear();
    }

    pub fn push(&mut self, intent: CampaignIntent) {
        match &intent {
            CampaignIntent::SetGlobalNumber { name, value } => {
                let key = name.to_ascii_lowercase();
                self.number_deltas.remove(&key);
                self.numbers.insert(key, *value);
            }
            CampaignIntent::AddGlobalNumber { name, delta } => {
                let key = name.to_ascii_lowercase();
                if let Some(v) = self.numbers.get_mut(&key) {
                    *v = v.saturating_add(*delta);
                } else {
                    *self.number_deltas.entry(key).or_insert(0) += *delta;
                }
            }
            CampaignIntent::SetGlobalBool { name, value } => {
                self.booleans.insert(name.to_ascii_lowercase(), *value);
            }
            CampaignIntent::SetGlobalString { name, value } => {
                self.strings
                    .insert(name.to_ascii_lowercase(), value.clone());
            }
            CampaignIntent::GoldDelta(d) => {
                self.gold_delta = self.gold_delta.saturating_add(*d);
            }
            CampaignIntent::ResourceDelta {
                components,
                chemicals,
            } => {
                self.components_delta = self.components_delta.saturating_add(*components);
                self.chemicals_delta = self.chemicals_delta.saturating_add(*chemicals);
            }
            _ => {}
        }
        self.intents.push(intent);
    }

    /// Reads global number `name` with read-your-own-writes overlay over `base`.
    pub fn read_number(&self, name: &str, base: i32) -> i32 {
        let key = name.to_ascii_lowercase();
        if let Some(&v) = self.numbers.get(&key) {
            v
        } else if let Some(&d) = self.number_deltas.get(&key) {
            base.saturating_add(d)
        } else {
            base
        }
    }

    /// Reads global boolean `name` with read-your-own-writes overlay over `base`.
    pub fn read_bool(&self, name: &str, base: bool) -> bool {
        self.booleans
            .get(&name.to_ascii_lowercase())
            .copied()
            .unwrap_or(base)
    }

    /// Reads global string `name` with read-your-own-writes overlay over `base`.
    pub fn read_string<'a>(&'a self, name: &str, base: &'a str) -> &'a str {
        self.strings
            .get(&name.to_ascii_lowercase())
            .map(String::as_str)
            .unwrap_or(base)
    }

    /// Reads gold with read-your-own-writes overlay over `base`.
    pub fn read_gold(&self, base: i32) -> i32 {
        base.saturating_add(self.gold_delta).max(0)
    }
}

/// Summary of one live entity across any active cell, frozen at Step 1 (`Seam 3` / `M2`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ActiveEntityEntry {
    pub id: SimId,
    pub cell: CellId,
    /// Position expressed in universe root sim units (for exact cross-cell distances!).
    pub root_pos_units: [f32; 3],
    pub alive: bool,
    pub downed: bool,
    pub in_party: bool,
    pub seat: Option<Seat>,
}

/// Immutable Step 1 snapshot of ALL live entities and party seats across every
/// active cell (`Seam 3`, `B1`, `H5`, `M2`).
#[derive(Debug, Clone, Default)]
pub struct PartyFacts {
    /// Whether the universe can have several cells. A cell alone never gets a
    /// view, so it has the default one.
    pub several_cells: bool,
    /// Every live entity across all active cells (`SimId -> ActiveEntityEntry`).
    pub entities: BTreeMap<SimId, ActiveEntityEntry>,
    /// Active cell currently containing each connected seat's controlled body.
    pub seat_cells: BTreeMap<Seat, CellId>,
    /// Every seat that sent a command for this tick, whichever cell got it.
    pub commands: BTreeSet<Seat>,
    /// Party leader entity id and its active cell.
    pub leader: Option<(SimId, CellId)>,
    /// True if ANY active cell is currently in combat.
    pub any_in_combat: bool,
    /// True if universe Step 1 decided the world is paused/frozen this tick (`B1`).
    pub universe_paused: bool,
    /// A switch of the combat mode is asked for or waits, and one of the cells
    /// blocks it, for example with a conversation. It waits in every cell then.
    pub mode_switch_waits: bool,
    /// The seats that go along when a seat leaves for another module. It is empty when
    /// everybody in the cell goes along.
    pub goes_with: BTreeMap<Seat, BTreeSet<Seat>>,
}

/// The [`PartyFacts`] of a tick, as one cell sees them. All cells share them.
#[derive(Resource, Debug, Clone, Default)]
pub struct UniversePartyView {
    /// Identity of the cell currently reading this view (`CellId::ROOT` in single-cell).
    pub local_cell: CellId,
    facts: Arc<PartyFacts>,
}

impl UniversePartyView {
    pub fn new(local_cell: CellId, facts: Arc<PartyFacts>) -> Self {
        Self { local_cell, facts }
    }
}

impl Deref for UniversePartyView {
    type Target = PartyFacts;

    fn deref(&self) -> &PartyFacts {
        &self.facts
    }
}

impl PartyFacts {
    /// Returns the active [`CellId`] owning `id`, if `id` is live in ANY active cell.
    pub fn cell_of(&self, id: SimId) -> Option<CellId> {
        self.entities.get(&id).map(|e| e.cell)
    }

    /// Returns `true` if `id` exists in ANY active cell (`GetIsObjectValid` across cells).
    pub fn is_valid(&self, id: SimId) -> bool {
        self.entities.contains_key(&id)
    }

    /// Returns `Some(true)` if `id` is known dead in another active cell,
    /// `Some(false)` if `id` is alive in another active cell, or `None` if unknown (`M2`).
    pub fn is_dead(&self, id: SimId) -> Option<bool> {
        self.entities.get(&id).map(|e| !e.alive)
    }

    /// Euclidean distance in metres between two live entities in ANY active cells
    /// (`GetDistanceBetween` / `GetDistanceToObject` never returning misleading `0.0`!).
    pub fn distance_m(&self, a: SimId, b: SimId, unit_m: f32) -> Option<f32> {
        let ea = self.entities.get(&a)?;
        let eb = self.entities.get(&b)?;
        let dx = (ea.root_pos_units[0] - eb.root_pos_units[0]) * unit_m;
        let dy = (ea.root_pos_units[1] - eb.root_pos_units[1]) * unit_m;
        let dz = (ea.root_pos_units[2] - eb.root_pos_units[2]) * unit_m;
        Some((dx * dx + dy * dy + dz * dz).sqrt())
    }
}

/// Entity pose visible through an open portal seam in an adjacent active cell (`H4`, `H9`, `M10`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SeamEntityPose {
    pub id: SimId,
    pub cell: CellId,
    /// Position already transformed into the *observing* cell's local sim units!
    pub pos_in_observer_units: [f32; 3],
    pub hp: i32,
    pub max_hp: i32,
    pub life: Life,
    pub side: Side,
}

/// One adjacent active cell visible through an open portal (`H4`, `H9`).
#[derive(Clone)]
pub struct PortalNeighbor {
    pub portal_id: u32,
    pub neighbor_cell: CellId,
    /// Transform from observing cell -> neighbor cell.
    pub to_neighbor: RigidXform,
    /// Transform from neighbor cell -> observing cell.
    pub from_neighbor: RigidXform,
    /// Portal entry point in the observing cell's local sim units (for RTwP melee/follow routing).
    pub portal_entry_units: [f32; 3],
    /// Immutable neighbor static collision level (`Arc<CombatLevel>`) for cross-seam LOS & thrown-saber traces!
    pub level: Arc<CombatLevel>,
    /// Neighbor door animation states frozen at Step 1 for deterministic closed-door occlusion!
    pub door_states: Vec<u8>,
    /// Entities inside or visible across the neighbor's seam band, projected into observer units.
    pub seam_entities: Vec<SeamEntityPose>,
}

/// Per-cell frozen Step 1 view of all open portal neighbors (`H4`, `H9`, `B5`).
#[derive(Resource, Clone, Default)]
pub struct PortalNeighborView {
    pub neighbors: Vec<PortalNeighbor>,
}

impl PortalNeighborView {
    /// Finds a visible cross-seam entity by `SimId` in any adjacent active cell.
    pub fn find_entity(&self, id: SimId) -> Option<(&PortalNeighbor, &SeamEntityPose)> {
        for neighbor in &self.neighbors {
            if let Some(pose) = neighbor.seam_entities.iter().find(|e| e.id == id) {
                return Some((neighbor, pose));
            }
        }
        None
    }

    /// Finds the portal entry point (in observer sim units) leading to `target_cell`.
    pub fn portal_entry_to(&self, target_cell: CellId) -> Option<[f32; 3]> {
        self.neighbors
            .iter()
            .find(|n| n.neighbor_cell == target_cell)
            .map(|n| n.portal_entry_units)
    }
}
