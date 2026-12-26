//! The world of a server that has no files of a game. Each universe has a port on a planet,
//! which is a flat field with ships on it. New players begin there. They board a ship, fly
//! into space and jump to the star systems of the other universes.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;
use std::sync::Arc;

use collision::BoxWorld;
use net::session::cells_msg::CellPlace;
use net::session::server::CellAbout;
use record::{ContentRecords, parse_record_toml};
use sim::motion::AnimTable;
use sim::{
    Beginning, CellFrame, CellId, Level, LevelCraft, NewCharacter, Origin, Seat, Universe,
    WorldConfig,
};
use sim_core::{IdShare, InternId};
use sim_world::engine::EngineBuilder;
use space_api::{GeneratedGalaxies, SpacePlugins, UniverseCatalog};
use universe_host::host::{CellChange, Cells, Used};

use crate::{Settings, World};

/// The owner of the records that the settings make.
const OWNER: &str = "kjk.server";
/// The cell of the port. The other cells are in space, and the universe makes them.
const PORT: CellId = CellId(0);

/// The ground goes so many metres in each direction.
const GROUND_M: f32 = 1_000.0;
/// The new players stand in rows of so many, so many metres apart.
const IN_A_ROW: u8 = 8;
const APART_M: f32 = 1.5;
/// The ships stand side by side, so many metres apart. The first one is so far in front of
/// the players.
const SHIPS_APART_M: f32 = 30.0;
const TO_SHIPS_M: f32 = 14.0;
/// The middle of a ship is so high above the ground. It then settles on it.
const SHIP_HIGH_M: f32 = 3.0;
/// The places where ships from space land are so far behind the players.
const TO_LANDINGS_M: f32 = -60.0;
const LANDINGS: u8 = 16;

/// The star systems, the vehicles, the factions and the animations that come with kjk, with the
/// changes of the settings.
pub struct Ports {
    settings: Settings,
    ports: Vec<Level>,
}

impl Ports {
    pub fn new(settings: &Settings) -> Result<Self, String> {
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
        for nth in 0..settings.universes.len() {
            own.extend(parse_record_toml(&site_of(settings, nth), "settings")?);
        }
        let records = records.with(&[(OWNER.to_string(), own)])?;
        let vehicles = vehicle_builtin::catalog(&records, &vehicle_builtin::models())
            .map_err(|problems| record::list_problems(&problems))?;
        let mut engine = EngineBuilder::new();
        space_builtin::register(&mut engine).map_err(|error| error.to_string())?;
        let plugins = SpacePlugins::of(&engine.build());
        let none = GeneratedGalaxies::default();
        let systems = space_builtin::catalog(&records, &vehicles, &plugins, &none)
            .map_err(|problems| record::list_problems(&problems))?;
        let factions = faction_builtin::catalog(&records)
            .map_err(|problems| record::list_problems(&problems))?;
        check_names(settings, &vehicles, &systems)?;
        let (vehicles, systems) = (Arc::new(vehicles), Arc::new(systems));
        let animations =
            record::animations(&records).map_err(|problems| record::list_problems(&problems))?;
        let (factions, animations) = (Arc::new(factions), Arc::new(animations));
        let ships: Vec<LevelCraft> = (0..settings.ships)
            .map(|nth| LevelCraft {
                vehicle: InternId::of(&settings.ship),
                at: ship_at(nth).map(f64::from),
                yaw_deg: 0.0,
                pilot: None,
            })
            .collect();
        let anims = Arc::new(AnimTable::stand_in());
        let port = |nth| {
            let ground = BoxWorld::floor(GROUND_M, 0.0, 1.0);
            Level::new(&module_of(nth), Arc::new(ground), Arc::clone(&anims))
                .with_stage_plugins(Vec::new())
                .with_vehicles(Arc::clone(&vehicles))
                .with_universe(Arc::clone(&systems))
                .with_faction_records(Arc::clone(&factions))
                .with_animations(Arc::clone(&animations))
                .with_crafts(ships.clone())
        };
        Ok(Self {
            settings: settings.clone(),
            ports: (0..settings.universes.len()).map(port).collect(),
        })
    }

    /// The record of the port of the universe `nth`, to which ships can fly down.
    pub fn site(nth: u16) -> InternId {
        InternId::of(&site_name(usize::from(nth)))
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

fn module_of(nth: usize) -> String {
    format!("port_{nth}")
}

fn site_name(nth: usize) -> String {
    format!("{OWNER}:site/{}", module_of(nth))
}

fn ship_at(nth: u8) -> [f32; 3] {
    [f32::from(nth) * SHIPS_APART_M, TO_SHIPS_M, SHIP_HIGH_M]
}

/// Where the player in `seat` begins.
fn player_at(seat: Seat) -> [f32; 3] {
    let (row, place) = (seat.0 / IN_A_ROW, seat.0 % IN_A_ROW);
    [f32::from(place) * APART_M, -f32::from(row) * APART_M, 0.0]
}

/// The records of the port of the universe `nth`. No other area of the planet is there.
fn site_of(settings: &Settings, nth: usize) -> String {
    let (site, planet) = (site_name(nth), &settings.universes[nth].planet);
    let module = module_of(nth);
    let mut text = format!(
        "schema = 1\n\n[[records]]\nrecord = {planet:?}\n[records.fields]\nsites = [{site:?}]\n\n[[records]]\nrecord = {site:?}\n[records.fields]\nmodule = {module:?}\nlandings = [\n"
    );
    for nth in 0..LANDINGS {
        let along = f32::from(nth) * SHIPS_APART_M;
        let _ = writeln!(
            text,
            "    {{ at = [{along:.1}, {TO_LANDINGS_M:.1}, 0.0], facing_deg = 0.0 }},"
        );
    }
    text.push_str("]\n");
    text
}

/// Every record that the settings name is there.
fn check_names(
    settings: &Settings,
    vehicles: &vehicle_api::VehicleCatalog,
    systems: &UniverseCatalog,
) -> Result<(), String> {
    if vehicles.vehicle(InternId::of(&settings.ship)).is_none() {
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
        let home = home.ok_or_else(|| format!("universe {nth}: there is no `{}`", one.planet))?;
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
        universe.set_space_lives(true);
        universe.set_home_in_space(Some(Origin::At(InternId::of(&settings.planet))));
        Ok(universe)
    }

    fn level_of(&self, nth: u16, cell: CellId, _: &str) -> Level {
        match cell {
            PORT => self.port(nth).clone(),
            _ => self.port(nth).as_open_space(),
        }
    }

    fn cells(&self, nth: u16) -> Box<dyn Cells> {
        Box::new(PortCells {
            port: self.port(nth).name().to_string(),
        })
    }

    fn settle(&self, nth: u16, universe: &mut Universe) {
        universe.set_elsewhere(self.elsewhere(nth));
        universe.set_space_traffic(self.settings.traffic);
    }
}

/// The port always runs.
struct PortCells {
    port: String,
}

impl Cells for PortCells {
    fn about(&mut self, _: CellId) -> Option<CellAbout> {
        Some(CellAbout {
            place: CellPlace::Record(self.port.clone()),
            level: None,
        })
    }

    fn choose(
        &mut self,
        _: u64,
        _: &BTreeMap<CellId, Used>,
        _: &BTreeSet<CellId>,
    ) -> Vec<CellChange> {
        Vec::new()
    }

    fn new_character(&mut self, seat: Seat, active: &BTreeSet<CellId>) -> Option<NewCharacter> {
        active.contains(&PORT).then(|| NewCharacter {
            cell: PORT,
            at: player_at(seat),
            yaw: 90.0,
            sheet: WorldConfig::one_seat().sheet,
        })
    }

    // The host says it too (`HostEvent::Failed`).
    fn failed(&mut self, _: CellId, _: &str) {}
}
