//! The world of a server that has no files of a game. Every planet has a port, which is a flat
//! field. New players begin in the port that the settings name for their universe, and ships
//! stand there. They board a ship, fly into space and jump to the star systems of the other
//! universes. The other ports only run while somebody is there or flies down to them.

use std::collections::BTreeMap;
use std::sync::Arc;

use record::{ContentRecords, RecordPatch, parse_record_toml};
use server_port::Content;
use server_port::cells::{self, FIRST as PORT, PortCells};
use sim::hooks::ModHooks;
use sim::motion::AnimTable;
use sim::{Beginning, CellFrame, CellId, DetQuat, Level, Origin, Seat, Universe, WorldConfig};
use sim_core::{CraftPos, IdShare, InternId, Medium, PartInstanceId};
use sim_world::craft::RigidState;
use sim_world::engine::EngineBuilder;
use space_api::SpacePlugins;
use universe_host::host::Cells;
use vehicle_api::VehicleModels;

use crate::{Settings, World};

/// The owner of the records in the files that the settings name.
const OWNER: &str = "kjk.settings";
/// The new players stand in rows of so many, so many metres apart.
const IN_A_ROW: u8 = 8;
const APART_M: f32 = 1.5;
/// The ships stand side by side, so many metres apart. The first one is so far in front of
/// the players.
const SHIPS_APART_M: f32 = server_port::APART_M;
const TO_SHIPS_M: f32 = 14.0;
/// The middle of a ship is so high above the ground. It then settles on it.
const SHIP_HIGH_M: f32 = 3.0;

/// What the mods of a project add to its server. The game of each player needs the same mods.
#[derive(Default)]
pub struct Mods {
    /// Their code and the rules of the session.
    pub hooks: Option<Arc<dyn ModHooks>>,
    /// The records of each mod with its id, in the load order of the mods. The records in the
    /// settings come after them.
    pub records: Vec<(String, Vec<RecordPatch>)>,
    /// The ways to move that vehicles can have. Without them there are only those of kjk.
    pub vehicles: Option<VehicleModels>,
    /// The rules for travel and trade, and the generators of galaxies. Without them there are
    /// only those of kjk.
    pub space: Option<SpacePlugins>,
}

/// The star systems, the vehicles, the factions and the animations that come with kjk, with the
/// changes of the mods and of the settings.
pub struct Ports {
    settings: Settings,
    /// Where the new players of each universe begin.
    ports: Vec<Level>,
    /// The ports of all planets.
    others: Vec<(InternId, Level)>,
}

impl Ports {
    pub fn new(settings: &Settings) -> Result<Self, String> {
        Self::with_mods(settings, Mods::default())
    }

    /// The same for a server with the mods of a project.
    pub fn with_mods(settings: &Settings, mods: Mods) -> Result<Self, String> {
        let mut records: ContentRecords = vehicle_builtin::records()?;
        records.add(space_builtin::records()?)?;
        records.add(space_kotor::records(vfs::Game::Kotor1)?)?;
        records.add(faction_builtin::records()?)?;
        let mut own = Vec::new();
        for file in &settings.records {
            let name = file.display().to_string();
            let text = std::fs::read_to_string(file).map_err(|why| format!("{name}: {why}"))?;
            own.extend(parse_record_toml(&text, &name)?);
        }
        let mut patches = mods.records;
        patches.push((OWNER.to_string(), own));
        let records = records.with(&patches)?;
        let mut engine = EngineBuilder::new();
        space_builtin::register(&mut engine).map_err(|error| error.to_string())?;
        let engine = engine.build();
        engine.check_several_cells()?;
        let vehicles = mods.vehicles.unwrap_or_else(vehicle_builtin::models);
        let space = mods.space.unwrap_or_else(|| SpacePlugins::of(&engine));
        let content = Content {
            records,
            vehicles: &vehicles,
            space: &space,
            area: None,
        };
        let made = server_port::Ports::new(content, Arc::new(AnimTable::stand_in()))?;
        check_names(settings, &made)?;
        let port = |planet: &str| {
            // Nobody has files of Jedi Academy here, so all fights are those of KOTOR.
            made.level(planet)
                .with_combat_modes(combat_builtin::combat_modes())
                .with_stage_plugins(combat_builtin::stage_plugins())
                .with_odyssey_only(true)
                .with_mods(mods.hooks.clone())
        };
        let first = |own: &crate::UniverseSettings| port(&own.planet);
        let other = |planet: &String| (server_port::site(planet), port(planet));
        Ok(Self {
            settings: settings.clone(),
            ports: settings.universes.iter().map(first).collect(),
            others: made.planets().iter().map(other).collect(),
        })
    }

    /// Puts the ships into the first port of a new universe. They are not a part of its level,
    /// because the game of a player makes the level without the settings.
    pub(crate) fn add_ships(&self, universe: &mut Universe) -> Result<(), String> {
        let catalog = Arc::clone(self.port(0).vehicles());
        let ship = catalog.vehicle(InternId::of(&self.settings.ship));
        let ship = ship.ok_or("the vehicle for the ports is gone")?;
        for nth in 0..self.settings.ships {
            let at = CraftPos::from_metres(ship_at(nth).map(f64::from));
            let at = at.ok_or("a ship is out of reach")?;
            let body = RigidState::at(at, DetQuat::IDENTITY);
            // The universe gives the parts their numbers.
            let craft = catalog.new_craft(ship, body, Medium::Air, PartInstanceId::default);
            let added = universe.spawn_craft_in_cell(PORT, &craft);
            added.ok_or("no number is left for a ship")?;
        }
        Ok(())
    }

    fn port(&self, nth: u16) -> &Level {
        &self.ports[usize::from(nth)]
    }

    /// The star systems that belong to other universes than `nth`, each with its universe.
    fn elsewhere(&self, nth: u16) -> BTreeMap<InternId, u16> {
        let universes = self.settings.universes.iter();
        let named: BTreeMap<InternId, u16> = (0..)
            .zip(universes)
            .flat_map(|(nth, one)| {
                one.systems
                    .iter()
                    .map(move |name| (InternId::of(name), nth))
            })
            .collect();
        let systems = self.port(nth).universe();
        let mut all: BTreeMap<InternId, u16> = (systems.systems())
            .map(|system| (system.id, named.get(&system.id).copied().unwrap_or(0)))
            .collect();
        all.retain(|_, owner| *owner != nth);
        all
    }
}

fn ship_at(nth: u8) -> [f32; 3] {
    [f32::from(nth) * SHIPS_APART_M, TO_SHIPS_M, SHIP_HIGH_M]
}

/// Where the player in `seat` begins.
fn player_at(seat: Seat) -> [f32; 3] {
    let (row, place) = (seat.0 / IN_A_ROW, seat.0 % IN_A_ROW);
    [f32::from(place) * APART_M, -f32::from(row) * APART_M, 0.0]
}

/// Every record that the settings name is there.
fn check_names(settings: &Settings, made: &server_port::Ports) -> Result<(), String> {
    let systems = made.stars();
    if made
        .vehicles()
        .vehicle(InternId::of(&settings.ship))
        .is_none()
    {
        return Err(format!("there is no vehicle `{}`", settings.ship));
    }
    for (nth, one) in settings.universes.iter().enumerate() {
        let missing =
            (one.systems.iter()).find(|name| systems.system(InternId::of(name)).is_none());
        if let Some(name) = missing {
            return Err(format!("universe {nth}: there is no star system `{name}`"));
        }
        let planet = InternId::of(&one.planet);
        let home = systems.systems().find(|one| one.places.contains(&planet));
        let home = home.filter(|_| made.planets().contains(&one.planet));
        let home = home.ok_or_else(|| {
            format!(
                "universe {nth}: there is no planet, moon or station `{}`",
                one.planet
            )
        })?;
        let owner = (settings.universes.iter())
            .position(|one| (one.systems.iter()).any(|name| InternId::of(name) == home.id))
            .unwrap_or(0);
        if owner != nth {
            return Err(format!(
                "universe {nth}: `{}` is in a star system of the universe {owner}",
                one.planet
            ));
        }
    }
    Ok(())
}

impl World for Ports {
    fn begin(&self, nth: u16, clock: (u64, u64)) -> Result<Universe, String> {
        let settings = self.settings.universe(nth)?;
        let mut universe = Universe::of_server(Beginning {
            share: IdShare {
                nth,
                of: self.settings.universes.len() as u16,
            },
            clock,
            max_active_cells: self.settings.cells,
            seats: self.settings.seats,
            root: CellFrame::root(PORT),
            level: self.port(nth).clone(),
            config: WorldConfig::one_seat(),
            rules: Arc::new(rules::RuleBook::defaults()),
        })?;
        self.add_ships(&mut universe)?;
        universe.set_space_lives(true);
        universe.set_home_in_space(Some(Origin::At(InternId::of(&settings.planet))));
        Ok(universe)
    }

    fn level_of(&self, nth: u16, cell: CellId, _: &str) -> Level {
        match (cell, cells::other(&self.others, cell)) {
            (PORT, _) => self.port(nth).clone(),
            (_, Some((_, level))) => level.clone(),
            _ => self.port(nth).as_open_space(),
        }
    }

    fn cells(&self, nth: u16) -> Box<dyn Cells> {
        let begins = |seat| (player_at(seat), 90.0, WorldConfig::one_seat().sheet);
        let first = self.port(nth).name();
        Box::new(PortCells::new(first, &self.others, begins))
    }

    fn settle(&self, nth: u16, universe: &mut Universe) {
        universe.set_elsewhere(self.elsewhere(nth));
        universe.set_space_traffic(self.settings.traffic);
    }
}
