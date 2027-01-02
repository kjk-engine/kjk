//! Vehicles, ships and places in a real simulation, for the checks of other crates.
//!
//! `vehicle_probes` has the checks themselves. A crate that only needs such a place depends on
//! this one, so that a change of a check does not compile it again.

pub mod boarding;
pub mod charts;
pub mod crew;
pub mod crew_orders;
pub mod docks;
pub mod emplacements;
pub mod engine_parts;
pub mod forced;
pub mod game_ports;
pub mod getting_in;
pub mod guns;
pub mod hatches;
pub mod landing;
pub mod locks;
pub mod mounts;
pub mod news;
pub mod objects;
pub mod on_foot;
pub mod openings;
pub mod passages;
pub mod pods;
pub mod port_crews;
pub mod ports;
pub mod ramps;
pub mod rolling;
pub mod scripts;
pub mod servers;
pub mod ship_areas;
pub mod squads;
pub mod story_ships;
pub mod systems;
pub mod traffic;
pub mod travel;
pub mod turrets;

use collision::{BoxWorld, CollisionWorld, Solid, UNIT};
use record::ContentRecords;
use sim::action::{Action, Call, CheatOrder};
use sim::cheats::Rule;
use sim::motion::AnimTable;
use sim::{
    Command, Level, Seat, SnapshotHash, StepReason, TickInput, Universe, UniverseStep, WorldConfig,
};
use sim_core::quat::dot;
use sim_core::universe::{CellFrame, CellKind, GravityField};
use sim_core::{CellId, CraftPos, DetQuat, InternId, Medium, PartInstanceId, SimId};
use sim_world::craft::{AttachSlot, CraftBody, CraftState, RigidState};
use sim_world::motion::MotionState;
use sim_world::notice::Notice;
use std::sync::{Arc, OnceLock};
use vehicle_api::{PathDef, VehicleCatalog, VehicleModels};

/// The vehicles that come with kjk.
pub struct Builtin {
    /// `vehicle_builtin::records`.
    pub records: fn() -> Result<ContentRecords, String>,
    /// `vehicle_builtin::models`.
    pub models: fn() -> VehicleModels,
}

impl Builtin {
    fn records(&self) -> Result<ContentRecords, String> {
        (self.records)()
    }
}

static BUILTIN: OnceLock<Builtin> = OnceLock::new();

/// A program calls this before its first check. This crate and the game do not depend on
/// `vehicle_builtin`, so that a change of a handling model or of an AI pilot compiles neither of
/// them again.
pub fn provide(builtin: Builtin) {
    // The second call of a program brings the same vehicles.
    let _ = BUILTIN.set(builtin);
}

fn builtin() -> Result<&'static Builtin, String> {
    (BUILTIN.get()).ok_or_else(|| "the program did not call `vehicle_fixtures::provide`".into())
}

pub const CELL: CellId = CellId(0);

pub const PLAYER: Seat = Seat(0);

/// How long a tick is. The game runs at this rate.
pub const TICK_MS: u32 = 8;

pub const TICKS_A_SECOND: u64 = 1_000 / TICK_MS as u64;

/// Where the wall of the ground starts, in metres along the X axis.
pub const WALL_M: f32 = 300.0;

/// How thick the wall is. A bike at its fastest goes through more than this in
/// one tick, so a wall that is only looked at after the step does not stop it.
pub const WALL_THICK_M: f32 = 0.3;

pub const BIKE: &str = "kjk.vehicles:vehicle/speeder_bike";

pub const COURIER: &str = "kjk.vehicles:vehicle/courier";

/// The checked vehicles that come with kjk.
pub fn vehicles() -> Result<VehicleCatalog, String> {
    checked(&builtin()?.records()?)
}

/// The vehicles of kjk with the ships of KOTOR, and with those of KOTOR 2.
pub fn of_both_games() -> Result<[VehicleCatalog; 2], String> {
    let with = |game| {
        let mut records = builtin()?.records()?;
        records.add(space_kotor::records(game)?)?;
        checked(&records)
    };
    Ok([with(vfs::Game::Kotor1)?, with(vfs::Game::Kotor2)?])
}

/// The vehicles of kjk with the `records` of the mod `owner`, which are in the form of a file.
pub fn with_a_mod(owner: &str, records: &str) -> Result<VehicleCatalog, String> {
    with_files(owner, &[records])
}

/// The same for a mod with several files.
pub fn with_files(owner: &str, files: &[&str]) -> Result<VehicleCatalog, String> {
    let mut ours = Vec::new();
    for file in files {
        ours.extend(record::parse_record_toml(file, "mod.rec.toml")?);
    }
    checked(&builtin()?.records()?.with(&[(owner.into(), ours)])?)
}

pub fn checked(records: &ContentRecords) -> Result<VehicleCatalog, String> {
    content_catalog::vehicles(records, &(builtin()?.models)())
        .map_err(|problems| record::list_problems(&problems))
}

/// A flat ground with a wall across it.
pub fn ground() -> BoxWorld {
    let wall = Solid::level([WALL_M, -200.0, -1.0], [WALL_M + WALL_THICK_M, 200.0, 20.0]);
    BoxWorld::floor(1_000.0, 0.0, 1.0).with(wall)
}

/// A module with nothing in it. The scripts and the console run only in one.
pub fn empty_module() -> Result<sim::module::ModuleData, String> {
    let ground = sim::determinism::proving_ground();
    let mut module = (**ground.module().ok_or("the ground has no module")?).clone();
    module.placements.clear();
    module.entry.position = [0.0; 3];
    module.entry.yaw = 0.0;
    Ok(module)
}

/// A level of `solids` with the vehicles of `catalog`.
pub fn level_on(
    solids: impl CollisionWorld + Send + Sync + 'static,
    catalog: VehicleCatalog,
) -> Result<Level, String> {
    let library = sim::probe::library_of([], sim::inventory::Catalog::default());
    let level = Level::new("ground", Arc::new(solids), Arc::new(AnimTable::stand_in()))
        .with_stage_plugins(Vec::new())
        .with_module(empty_module()?)
        .with_scripts(library)
        .with_vehicles(Arc::new(catalog));
    Ok(level)
}

/// One cell with one player and one vehicle.
pub struct Drive {
    pub universe: Universe,
    pub level: Level,
    pub player: SimId,
    pub craft: SimId,
    pub tick: u64,
    /// How far behind the host the player sees everybody else, in milliseconds.
    pub lag_ms: u16,
    /// The hash of the universe after each second, with its tick.
    pub hashes: Vec<(u64, SnapshotHash)>,
}

impl Drive {
    /// `at` is where the vehicle's middle starts, in metres from the player's
    /// soles.
    pub fn new(vehicle: &str, at: [f64; 3], space: bool) -> Result<Self, String> {
        Self::with(vehicle, at, space, (ground(), vehicles()?))
    }

    /// [`Self::new`] in another level and with other vehicles.
    pub fn with(
        vehicle: &str,
        at: [f64; 3],
        space: bool,
        (solids, catalog): (impl CollisionWorld + Send + Sync + 'static, VehicleCatalog),
    ) -> Result<Self, String> {
        Self::on_foot(solids, catalog, space)?.parked(vehicle, at, space)
    }

    /// Puts a new vehicle into the level of a player who is on foot.
    pub fn parked(mut self, vehicle: &str, at: [f64; 3], space: bool) -> Result<Self, String> {
        let drive = &mut self;
        let soles = soles(&drive.character()?);
        let at = std::array::from_fn(|axis| f64::from(soles[axis]) + at[axis]);
        let catalog = Arc::clone(drive.level.vehicles());
        let def = (catalog.vehicle(InternId::of(vehicle))).ok_or("there is no such vehicle")?;
        let at = CraftPos::from_metres(at).ok_or("the place is out of reach")?;
        let medium = if space { Medium::Vacuum } else { Medium::Air };
        let mut parts = 0;
        let craft = catalog.new_craft(def, RigidState::at(at, DetQuat::IDENTITY), medium, || {
            parts += 1;
            PartInstanceId(parts)
        });
        drive.craft =
            (drive.universe.spawn_craft_in_cell(CELL, &craft)).ok_or("no number is left")?;
        Ok(self)
    }

    /// The player alone, in a level of `solids` that has the vehicles of
    /// `catalog`. `craft` names nothing yet.
    pub fn on_foot(
        solids: impl CollisionWorld + Send + Sync + 'static,
        catalog: VehicleCatalog,
        space: bool,
    ) -> Result<Self, String> {
        Self::in_level(level_on(solids, catalog)?, space)
    }

    /// The player alone in `level`.
    pub fn in_level(level: Level, space: bool) -> Result<Self, String> {
        Self::with_seats(level, space, 1)
    }

    /// `seats` players in `level`. The first one is the player of this drive.
    pub fn with_seats(level: Level, space: bool, seats: u8) -> Result<Self, String> {
        let mut frame = CellFrame::root(CELL);
        if space {
            frame = frame.of_kind(CellKind::Space);
            (frame.gravity, frame.medium) = (GravityField::ZeroG, Medium::Vacuum);
        }
        Self::in_frame(level, frame, seats)
    }

    /// `seats` players in `level`, whose cell has the frame `frame`.
    pub fn in_frame(level: Level, frame: CellFrame, seats: u8) -> Result<Self, String> {
        Self::among_cells(3, level, frame, seats)
    }

    /// The same in a universe with at most `most` active cells.
    pub fn among_cells(
        most: u16,
        level: Level,
        frame: CellFrame,
        seats: u8,
    ) -> Result<Self, String> {
        let config = WorldConfig {
            seats,
            ..WorldConfig::one_seat()
        };
        let mut universe = Universe::new_multi_cell(most, CELL, frame, config, level.clone())
            .map_err(|error| format!("{error:?}"))?;
        let player = (universe.cell_mut(CELL))
            .and_then(|cell| Some(cell.snapshot().body(PLAYER)?.id))
            .ok_or("there is no player")?;
        Ok(Self {
            universe,
            level,
            player,
            craft: SimId(u32::MAX),
            tick: 0,
            lag_ms: 0,
            hashes: Vec::new(),
        })
    }

    /// Lets the player cheat and asks for `vehicle` as the console does. The
    /// crafts and riders that are in the cell afterwards, by rising number.
    pub fn call(&mut self, vehicle: &str) -> Result<Vec<(SimId, CraftState)>, String> {
        let allowed = CheatOrder::Policy(Rule::Host);
        self.step(Command::default(), Some(Action::Cheat(allowed)));
        let vehicle = InternId::of(vehicle);
        let order = CheatOrder::Vehicle(Call {
            vehicle,
            pilot: None,
            count: 1,
            is_ally: false,
        });
        self.step(Command::default(), Some(Action::Cheat(order)));
        let cell = self.universe.cell_mut(CELL).ok_or("no cell")?;
        Ok(cell.snapshot().crafts.clone())
    }

    /// A bike next to the player, who stands still.
    pub fn bike() -> Result<Self, String> {
        Self::new(BIKE, [0.0, 2.0, 0.9], false)
    }

    /// A bike with the player on it.
    pub fn riding() -> Result<Self, String> {
        let mut drive = Self::bike()?;
        drive.enter(0);
        drive.seated(0)?;
        Ok(drive)
    }

    /// The courier in space with the player in the pilot's seat.
    pub fn flying() -> Result<Self, String> {
        // The pilot's seat is 1 m above the player.
        let mut drive = Self::new(COURIER, [-6.5, -0.6, 1.0], true)?;
        drive.enter(0);
        drive.seated(0)?;
        Ok(drive)
    }

    /// One tick of the game.
    pub fn step(&mut self, command: Command, action: Option<Action>) -> UniverseStep {
        let mut input = TickInput::default();
        input.insert(PLAYER, command);
        input.set_view_lag(PLAYER, self.lag_ms);
        if let Some(action) = action {
            input.act(PLAYER, action);
        }
        self.tick(&input)
    }

    /// One tick with what all players do.
    pub fn tick(&mut self, input: &TickInput) -> UniverseStep {
        self.tick += 1;
        let step = (self.universe).step(self.tick, input, TICK_MS, StepReason::Authority);
        if self.tick.is_multiple_of(TICKS_A_SECOND) {
            self.hashes.push((self.tick, step.universe_hash()));
        }
        step
    }

    pub fn run(&mut self, command: Command, seconds: f32) {
        for _ in 0..(seconds * TICKS_A_SECOND as f32) as u64 {
            self.step(command, None);
        }
    }

    /// The player gets into the seat `seat` and sits there afterwards.
    pub fn enter(&mut self, seat: u8) {
        let vehicle = self.craft;
        self.step(
            Command::default(),
            Some(Action::EnterSeat { vehicle, seat }),
        );
        self.finishes();
    }

    pub fn state(&mut self) -> Result<CraftState, String> {
        self.universe
            .craft(self.craft)
            .ok_or("the vehicle is gone".into())
    }

    /// Where the vehicle is and how it moves.
    pub fn body(&mut self) -> Result<CraftBody, String> {
        self.state()?.body.ok_or("the vehicle has no body".into())
    }

    pub fn character(&mut self) -> Result<MotionState, String> {
        let snapshot = (self.universe.cell_mut(CELL)).ok_or("no cell")?.snapshot();
        (snapshot.entities.iter())
            .find(|entity| entity.id == self.player)
            .and_then(|entity| entity.player)
            .ok_or("the player is gone".into())
    }

    /// The seat that the player sits in, by what the player knows and by what
    /// the vehicle knows.
    pub fn seat(&mut self) -> Result<Option<u8>, String> {
        let (player, craft) = (self.player, self.craft);
        let on = (self.universe.craft(player)).and_then(|state| state.attached);
        let seats = self.state()?.seats.ok_or("the vehicle has no seats")?.0;
        let taken: Vec<u8> = (0u8..)
            .zip(&seats)
            .filter(|(_, seat)| seat.occupant == Some(player))
            .map(|(nth, _)| nth)
            .collect();
        match (on.map(|on| (on.parent, on.slot)), taken.as_slice()) {
            (None, []) => Ok(None),
            (Some((parent, AttachSlot::Seat(own))), [seat]) if parent == craft && own == *seat => {
                Ok(Some(own))
            }
            (on, taken) => Err(format!(
                "the player has {on:?}, and the vehicle has the player in the seats {taken:?}"
            )),
        }
    }

    /// Everything in the cell now.
    pub fn snapshot(&mut self) -> Result<sim::Snapshot, String> {
        let cell = self.universe.cell_mut(CELL).ok_or("no cell")?;
        Ok(cell.snapshot())
    }

    /// The level of the first cell.
    pub const fn level(&self) -> &Level {
        &self.level
    }

    /// The vehicles that the level knows.
    pub fn catalog(&self) -> &VehicleCatalog {
        self.level.vehicles()
    }

    /// The path that `vehicle` follows.
    pub fn path(&self, vehicle: &str) -> Result<&PathDef, String> {
        let catalog = self.catalog();
        (catalog.vehicle(InternId::of(vehicle)))
            .and_then(|vehicle| catalog.path(vehicle))
            .ok_or_else(|| format!("`{vehicle}` has no path"))
    }

    /// The number of the player's character.
    pub const fn player(&self) -> SimId {
        self.player
    }

    /// The number of the vehicle.
    pub const fn vehicle(&self) -> SimId {
        self.craft
    }

    /// Changes the rules of the first cell, as a project can, and returns all of them.
    pub fn change_rules(
        &mut self,
        change: impl FnOnce(&mut rules::RuleBook),
    ) -> Result<Arc<rules::RuleBook>, String> {
        let cell = self.universe.cell_mut(CELL).ok_or("no cell")?;
        let mut rules = cell.sim().rules().clone();
        change(&mut rules);
        let rules = Arc::new(rules);
        cell.sim_mut().set_rules(Arc::clone(&rules));
        Ok(rules)
    }

    pub fn seated(&mut self, seat: u8) -> Result<(), String> {
        match self.seat()? {
            Some(own) if own == seat => Ok(()),
            other => Err(format!("the player is in {other:?} and not in seat {seat}")),
        }
    }

    /// What the players were told since the last question.
    pub fn notices(&mut self) -> Vec<Notice> {
        let cell = self.universe.cell_mut(CELL);
        let told = cell.map(|cell| cell.take_notices()).into_iter().flatten();
        told.map(|(_, notice)| notice).collect()
    }
}

/// Where a character stands, in metres.
pub fn soles(state: &MotionState) -> [f32; 3] {
    let [x, y, z] = state.origin;
    [x, y, z + sim::motion::SOLE_Z].map(|units| units * UNIT)
}

pub fn ahead(share: f32) -> Command {
    Command {
        forward: (share * 127.0) as i8,
        ..Command::default()
    }
}

pub fn holding(command: Command, buttons: u16) -> Command {
    Command {
        extra: command.extra | u64::from(buttons),
        ..command
    }
}

pub fn length(way: [f32; 3]) -> f32 {
    dot(way.map(f64::from), way.map(f64::from)).sqrt() as f32
}
