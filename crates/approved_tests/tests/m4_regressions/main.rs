//! Checks for the faults that the review of Milestone 4 found: campaign
//! changes lost or doubled between cells, what a character loses on its way
//! through a portal, scripts that no longer reach their area, and loads that
//! were cancelled halfway. `interest` and `waits` check what Milestone 5 adds
//! to a universe for its co-op players.

mod anchors;
mod bodies;
mod broken;
mod campaign;
mod crossing;
mod engine_parts;
mod event_log;
mod host;
mod ids;
mod interest;
mod large_battles;
mod loading;
mod long_runs;
mod missing_vehicle_pieces;
mod mod_animations;
mod mod_factions;
mod mod_interactions;
mod mod_screens;
mod modes;
mod module_moves;
mod origins;
mod places;
mod pr1387_fixes;
mod pushes;
mod scripts;
mod seams;
mod server_stops;
mod ship_rooms;
mod ships_taken;
mod stops;
mod threads;
mod trades;
mod visitors;
mod waits;

use std::sync::Arc;

use script_ncs::catalog::Catalog;
use script_ncs::compile::compile;
use script_ncs::vm::ObjectId;
use sim::combat::missiles::Missile;
use sim::combat::sheet::{Weapon, factions};
use sim::inventory::Item;
use sim::module::Repute;
use sim::probe::Checks;
use sim::script::{Library, Pending, Talents};
use sim::{
    CellFrame, CellId, Level, PortalSpec, Seat, SimId, Snapshot, StepReason, TickInput, Universe,
    UniverseHead, UniverseLoadPolicy, UniverseStep, WorldConfig,
};

const A: CellId = CellId(0);
const B: CellId = CellId(1);
const C: CellId = CellId(2);

/// How far each cell lies from the one before it, in sim units. Multiples of 5
/// are whole millimetres, so a crossing rounds nothing.
const APART: [i32; 3] = [200, 0, 65];

fn frame(id: CellId, place: usize) -> CellFrame {
    CellFrame::at_units(id, APART.map(|units| units * place as i32))
}

/// Fails with the text of every check that did not pass.
fn all_pass(checks: Checks) {
    let failed: Vec<String> = checks
        .into_iter()
        .filter_map(|(name, result)| Some(format!("{name}: {}", result.err()?)))
        .collect();
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

/// A universe with one active cell for each of `cells`, side by side. The seats
/// are in the first.
fn universe(cells: &[(CellId, Level)], seats: u8) -> Universe {
    universe_with(cells, seats, frame)
}

/// `universe` with other frames. `frame` makes them from the number and the
/// place of each cell.
fn universe_with(
    cells: &[(CellId, Level)],
    seats: u8,
    frame: impl Fn(CellId, usize) -> CellFrame,
) -> Universe {
    let config = WorldConfig {
        seats,
        ..WorldConfig::one_seat()
    };
    universe_of(cells, config, frame)
}

/// `universe_with` for another start than that of one player.
fn universe_of(
    cells: &[(CellId, Level)],
    config: WorldConfig,
    frame: impl Fn(CellId, usize) -> CellFrame,
) -> Universe {
    approved_tests::init_stage_plugins();
    let (first, level) = cells[0].clone();
    let most = cells.len().max(3) as u8;
    let mut universe =
        Universe::new_multi_cell(most, first, frame(first, 0), config, level).expect("first cell");
    for (place, (id, level)) in cells.iter().enumerate().skip(1) {
        universe
            .activate_cell(*id, frame(*id, place), level.clone(), config)
            .unwrap_or_else(|error| panic!("cell {id:?}: {error}"));
    }
    universe
}

fn arenas(ids: &[CellId]) -> Vec<(CellId, Level)> {
    ids.iter().map(|id| (*id, Level::arena())).collect()
}

fn step(universe: &mut Universe, tick: u64) -> UniverseStep {
    universe.step(tick, &TickInput::default(), 8, StepReason::Authority)
}

fn snapshot(universe: &mut Universe, cell: CellId) -> Snapshot {
    universe.cell_mut(cell).expect("active cell").snapshot()
}

/// Changes the snapshot of `cell` and puts it back. The scripts' state is in no
/// snapshot, so it stays as it was, with the cell's own counters.
fn edit(universe: &mut Universe, cell: CellId, change: impl FnOnce(&mut Snapshot)) {
    let sim = universe.cell_mut(cell).expect("active cell").sim_mut();
    let mut snapshot = sim.snapshot();
    change(&mut snapshot);
    let (level, scripts) = (sim.level().clone(), sim.script_state().clone());
    sim.restore_from(&snapshot, &level).expect("it restores");
    sim.set_script_state(scripts);
}

/// Where the player with the body `id` is, in sim units.
fn origin(snapshot: &mut Snapshot, id: SimId) -> &mut [f32; 3] {
    let body = (snapshot.entities.iter_mut()).find(|entity| entity.id == id);
    let player = body.and_then(|body| body.player.as_mut());
    &mut player.expect("the player has a body").origin
}

/// Moves the player with the body `id` to another cell with the same ground,
/// where it stands in the same place.
fn move_over(universe: &mut Universe, id: SimId, from: CellId, to: CellId) {
    let stood = *origin(&mut snapshot(universe, from), id);
    assert!(universe.rehome_entity(id, from, to));
    edit(universe, to, |cell| *origin(cell, id) = stood);
}

fn save(universe: &mut Universe) -> UniverseHead {
    UniverseHead::decode(&universe.to_head().encode()).expect("it reads back")
}

/// The universe of a save whose cells have the levels that `level` returns.
fn load_cells(head: &UniverseHead, level: impl Fn(CellId) -> Level) -> Universe {
    let policy = UniverseLoadPolicy::default();
    (Universe::from_head(head, level, policy))
        .expect("it loads")
        .universe
}

/// The universe of a save whose cells all have the level `level`.
fn load(head: &UniverseHead, level: &Level) -> Universe {
    load_cells(head, |_| level.clone())
}

/// Whether two places in metres are less than a millimetre apart on each axis.
fn close(at: [f32; 3], expected: [f32; 3]) -> bool {
    at.iter()
        .zip(expected)
        .all(|(at, to)| (at - to).abs() < 1e-3)
}

fn avatar(universe: &mut Universe, seat: Seat) -> SimId {
    let cell = universe.seat_cell(seat).expect("the seat is in a cell");
    let snapshot = snapshot(universe, cell);
    let body = (snapshot.entities.iter()).find(|entity| entity.kind == sim::Kind::Avatar(seat));
    body.expect("the seat has a body").id
}

/// Puts a commoner of faction 1 into `cell`, close to its origin.
fn commoner(universe: &mut Universe, cell: CellId) -> SimId {
    (universe.spawn_npc_in_cell(cell, "COMMONER", "n_common", [8.0, 8.0, 40.0], 500, 1))
        .expect("the cell has ids left")
}

/// An open doorway from A to B, half way between their origins.
fn portal() -> PortalSpec {
    PortalSpec {
        id: 1,
        cell_a: A,
        cell_b: B,
        a_to_b_min_units: [105.0, -120.0, -64.0],
        a_to_b_max_units: [140.0, 120.0, 256.0],
        b_to_a_min_units: [-140.0, -120.0, -129.0],
        b_to_a_max_units: [-105.0, 120.0, 191.0],
        band_half_depth_units: 160.0,
        open: true,
    }
}

/// A blaster shot of `owner` at `base` that flies for 5 seconds.
fn shot(owner: SimId, base: [f32; 3], velocity: [f32; 3]) -> Missile {
    Missile {
        owner,
        weapon: Weapon::plain(12, 1, 6, (20, 2), 1, [0, 0, 0]),
        cadence_ms: 400,
        share: 0,
        base,
        from_ms: 0,
        velocity,
        half_size: 2.0,
        blockable: true,
        until_ms: 5_000,
        lob: None,
        held: None,
        scripted: false,
        power: false,
    }
}

/// A script library with nothing in it, with which a cell runs its scripts' step.
fn library() -> Library {
    scripted([])
}

/// The functions that the scripts of these tests call.
const FUNCTIONS: &str = "\
#define ENGINE_NUM_STRUCTURES 4
#define ENGINE_STRUCTURE_0 effect
#define ENGINE_STRUCTURE_1 event
#define ENGINE_STRUCTURE_2 location
#define ENGINE_STRUCTURE_3 talent
int SHAPE_SPHERE = 4;
int OBJECT_TYPE_CREATURE = 1;
int DURATION_TYPE_TEMPORARY = 1;
// 0
object GetArea(object oTarget);
// 1
void SignalEvent(object oObject, event evToRun);
// 2
event EventUserDefined(int nUserDefinedEventNumber);
// 3
int GetUserDefinedEventNumber();
// 4
void IncrementGlobalNumber(string sIdentifier, int nAmount);
// 5
void StartNewModule(string sModuleName, string sWayPoint);
// 6
void DelayCommand(float fSeconds, action aActionToDelay);
// 7
void ActionDoCommand(action aActionToDo);
// 8
void ActionWait(float fSeconds);
// 9
int GetGlobalNumber(string sIdentifier);
// 10
void SetGlobalNumber(string sIdentifier, int nValue);
// 11
int GetGlobalBoolean(string sIdentifier);
// 12
void SetGlobalBoolean(string sIdentifier, int nValue);
// 13
string GetGlobalString(string sIdentifier);
// 14
void SetGlobalString(string sIdentifier, string sValue);
// 15
void SetGlobalLocation(string sIdentifier, location lValue);
// 16
location GetLocation(object oObject);
// 17
void GiveGoldToCreature(object oCreature, int nGP);
// 18
void AddJournalQuestEntry(string szPlotID, int nState, int bAllowOverrideHigher);
// 19
object GetFirstObjectInShape(int nShape, float fSize, location lTarget, int bLineOfSight = 0, int nObjectFilter = 1, vector vOrigin = [0.0,0.0,0.0]);
// 20
object GetNextObjectInShape(int nShape, float fSize, location lTarget, int bLineOfSight = 0, int nObjectFilter = 1, vector vOrigin = [0.0,0.0,0.0]);
// 21
effect EffectForcePushed();
// 22
void ApplyEffectToObject(int nDurationType, effect eEffect, object oTarget, float fDuration = 0.0f);
// 23
int GetIsObjectValid(object oObject);
";

/// A script library with `scripts`, each by its name and with what its `main`
/// does.
fn scripted<const N: usize>(scripts: [(&str, &str); N]) -> Library {
    scripted_with(scripts, Default::default())
}

/// `scripted`, with the powers of `talents`.
fn scripted_with<const N: usize>(scripts: [(&str, &str); N], talents: Talents) -> Library {
    let catalog = Catalog::parse(FUNCTIONS).expect("the declarations parse");
    let build = |(name, body): (&str, &str)| {
        let source = format!("void main() {{ {body} }}");
        let program = compile(name, source.as_bytes(), &|_| None, &catalog);
        let program = program.unwrap_or_else(|error| panic!("{name}: {error:?}"));
        (name.to_string(), program)
    };
    let scripts = scripts.map(build).into();
    Library::new(catalog, scripts, talents)
}

/// Runs the script `name` on `caller` in the next step of `cell`.
fn run_script(universe: &mut Universe, cell: CellId, name: &str, caller: ObjectId) {
    let mut run = Pending::new(name, caller);
    run.origin_cell = cell;
    universe.with_cell_script_state_mut(cell, |state| state.pending.push_back(run));
}

/// An item with nothing special about it.
fn item(template: &str, holder: u32, stack: u16) -> Item {
    Item {
        template: template.into(),
        holder,
        slot: None,
        stack,
        charges: 0,
        droppable: true,
        plot: false,
        identified: true,
        infinite: false,
        non_equippable: false,
        upgrades: 0,
        fitted: Vec::new(),
    }
}

/// `level` with its module changed by `change`.
fn with_module(level: &Level, change: impl FnOnce(&mut sim::module::ModuleData)) -> Level {
    let mut data = sim::module::ModuleData::clone(level.module().expect("a module"));
    change(&mut data);
    level.clone().with_module(data)
}

/// The proving ground, where the faction `hostile` fights the players.
fn at_war(hostile: u8) -> Level {
    with_module(&approved_tests::proving_ground(), |module| {
        module.repute = Repute::at_war([factions::PLAYER, hostile]);
    })
}

/// A component of a mod: its name, how long its rows last, and where they store
/// places.
type Declared = (
    &'static str,
    sim::hooks::ComponentLifetime,
    sim::hooks::ComponentPlaces,
);

/// A mod that declares some components.
struct Declares(Vec<Declared>);

const MOD: &str = "test.cells";

impl Declares {
    /// `level` with this mod.
    fn in_level(self, level: Level) -> Level {
        level.with_mods(Some(Arc::new(self)))
    }
}

/// Writes a row of a component of [`MOD`] on `entity`, as a mod in `cell` does.
fn write_row(
    universe: &mut Universe,
    cell: CellId,
    component: &str,
    entity: SimId,
    bytes: Option<Vec<u8>>,
) {
    let write = sim::CampaignIntent::GameComponentWrite {
        mod_id: MOD.into(),
        component_id: component.into(),
        entity,
        bytes,
    };
    assert!(universe.queue_cell_intent(cell, write));
}

/// The rows of a component of [`MOD`] in `cell`. `None` when there is no row.
fn rows(universe: &mut Universe, cell: CellId, component: &str) -> Option<Vec<(SimId, Vec<u8>)>> {
    let sections = snapshot(universe, cell).mod_components;
    let section = sections.iter().find(|one| one.component_id == component);
    section
        .map(|section| section.rows.clone())
        .filter(|rows| !rows.is_empty())
}

impl sim::hooks::ModHooks for Declares {
    fn digest(&self) -> [u8; 32] {
        [0x4D; 32]
    }

    fn hooks(&self) -> sim::hooks::Hooks {
        let mut hooks = sim::hooks::Hooks::default();
        hooks.mod_ids.insert(0, MOD.into());
        for (index, (name, lifetime, places)) in (0..).zip(&self.0) {
            (hooks.component_places).insert((0, index), places.clone());
            hooks.components.push(sim::hooks::ComponentDescriptor {
                mod_id: MOD.into(),
                component_id: (*name).into(),
                size: sim::hooks::ComponentSize::Variable(512),
                sync: sim::hooks::ComponentSync::AllPeers,
                mod_index: 0,
                local_index: index,
            });
            hooks.component_lifetimes.insert((0, index), *lifetime);
        }
        hooks
    }
}
