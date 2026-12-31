//! The ports of a server that has no files of a game (`kjk_server`). A port is a flat field, and
//! each planet, moon and station has one. New players begin there, and ships land on it.
//!
//! The space stage of the game has these ports too, except at the station that the stage itself
//! belongs to ([`Area`]). A server that has the files of KOTOR ([`files`]) has ports as well, and
//! ships can also land in the areas of the game. The names of the ports begin with other letters
//! in each of these three worlds, because their star systems are different. [`cells`] decides
//! when a port or an area runs.
//!
//! The server and the game of each player make the port by themselves, and both get the same
//! one. The server sends only its name. The name is made of the planet and of the
//! [`fingerprint`] of the records of vehicles and star systems. A game whose records differ
//! from those of the server finds this out from the name, and it says so instead of showing
//! another world than the server has.

use std::fmt::Write;
use std::sync::Arc;

use collision::BoxWorld;
use faction_api::FactionCatalog;
use kjk_anim::AnimCatalog;
use record::{ContentRecords, RecordId, RecordProblem, list_problems, parse_record_toml};
use sim::Level;
use sim::motion::AnimTable;
use sim_core::InternId;
use space_api::{GeneratedGalaxies, SpacePlugins, UniverseCatalog};
use vehicle_api::{VehicleCatalog, VehicleModels};

pub mod cells;
pub mod files;

/// The owner of the records of the ports.
pub const OWNER: &str = "kjk.server";

/// The name of every port of a server without the files of a game begins with this.
const PREFIX: &str = "port";
/// The name of every port in a world with an area of the program's own begins with this.
const AREA_PREFIX: &str = "land";
/// The name of every port of a server that has the areas of a game begins with this.
const GAME_PREFIX: &str = "game";
/// The planet and the fingerprint have so many digits in the name. A module has a name of at
/// most 16 letters.
const DIGITS: usize = 6;
/// The bits of a number that the digits hold.
const BITS: u64 = (1 << (4 * DIGITS)) - 1;

/// The ground goes so many metres in each direction.
pub const GROUND_M: f32 = 1_000.0;
/// How thick the ground is.
pub const THICK_M: f32 = 1.0;
/// The landing places are side by side, so many metres apart.
pub const APART_M: f32 = 30.0;
/// The landing places are so far behind the place where new players begin.
const TO_LANDINGS_M: f32 = -60.0;
const LANDINGS: u8 = 16;

/// Why a game cannot show a port.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PortError {
    /// The game has other records of vehicles or star systems than the server.
    OtherRecords,
    /// The game has no planet with this port.
    NoPlanet,
    Records(String),
}

impl std::fmt::Display for PortError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::OtherRecords => f.write_str(
                "the server has other vehicles or star systems than your game. Play with a profile that has the same mods as the server, or with one that has no mods",
            ),
            Self::NoPlanet => f.write_str("your game does not have the planet of this server"),
            Self::Records(why) => f.write_str(why),
        }
    }
}

/// A number for `records`. Two programs with the same vehicles, parts and star systems have the
/// same number. It does not matter which mod a record comes from.
pub fn fingerprint(records: &ContentRecords) -> Result<u64, String> {
    let add = |sum: u64, bytes: &[u8]| {
        let add = |sum: u64, byte: &u8| (sum ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3);
        bytes.iter().fold(sum, add)
    };
    let mut sum = InternId::of(OWNER).0;
    // The JSON of a record has its fields in the order of their names.
    for (id, record) in records.iter() {
        sum = add(sum, format!("{id} {}\n", record.json()?).as_bytes());
    }
    for (name, bytes) in records.files() {
        sum = add(add(sum, format!("{name}\n").as_bytes()), bytes);
    }
    // The name of a port has only the last digits, and every byte counts in the first ones.
    Ok(sum ^ (sum >> 32))
}

/// The name of the port on `planet`, in a world whose records have the fingerprint `print`.
fn name(prefix: &str, planet: InternId, print: u64) -> String {
    let (planet, print) = (planet.0 & BITS, print & BITS);
    format!("{prefix}{planet:0DIGITS$x}{print:0DIGITS$x}")
}

/// Whether `level` is the name of a port.
pub fn is_port(level: &str) -> bool {
    parts(level).is_some()
}

/// Whether the port with the name `level` is one of a server that has the files of a game. Its
/// characters then have the items and the classes of the game ([`files::tables`]).
pub fn has_tables(level: &str) -> bool {
    parts(level).is_some_and(|(prefix, ..)| prefix == GAME_PREFIX)
}

/// The first letters in the name of a port, and the last digits of the planet and of the
/// fingerprint.
fn parts(level: &str) -> Option<(&'static str, u64, u64)> {
    let begins = |prefix: &&str| level.starts_with(*prefix);
    let prefix = [PREFIX, AREA_PREFIX, GAME_PREFIX]
        .into_iter()
        .find(begins)?;
    let digits = level.strip_prefix(prefix)?;
    let are_right = digits.len() == 2 * DIGITS && digits.bytes().all(|own| own.is_ascii_hexdigit());
    let (planet, print) = digits.split_at_checked(DIGITS).filter(|_| are_right)?;
    let number = |digits| u64::from_str_radix(digits, 16).ok();
    Some((prefix, number(planet)?, number(print)?))
}

/// The record of the port on `planet`, to which ships can fly down.
pub fn site(planet: &str) -> InternId {
    InternId::of(&site_name(planet))
}

fn site_name(planet: &str) -> String {
    let planet = planet.replace([':', '/', '.'], "_");
    format!("{OWNER}:site/{planet}")
}

/// The middles of the landing places, in metres.
pub fn landings() -> impl Iterator<Item = [f32; 2]> {
    (0..LANDINGS).map(|nth| [f32::from(nth) * APART_M, TO_LANDINGS_M])
}

/// The planets, the moons and the stations in `records` that have a port. A station that is a
/// ship itself has none, because other ships dock at it.
fn planets(records: &ContentRecords) -> Result<Vec<String>, String> {
    let mut found = Vec::new();
    for (id, record) in records.iter() {
        let fields = record.json()?;
        let has_port = match id.content_kind() {
            Some("body") => matches!(fields["kind"].as_str(), Some("planet" | "moon")),
            Some("station") => fields.get("vehicle").is_none(),
            _ => false,
        };
        if has_port {
            found.push(id.to_string());
        }
    }
    Ok(found)
}

/// The areas of the games stay on the map, but no ship can land in them.
fn without_landings(records: &ContentRecords) -> String {
    let sites = records.of_kind("site");
    let sites = sites.map(|(id, _)| {
        format!("\n[[records]]\nrecord = \"{id}\"\n[records.fields]\nlandings = []\n")
    });
    std::iter::once("schema = 1\n".to_string())
        .chain(sites)
        .collect()
}

/// The records of the port with the name `port` on `planet`, which has the areas `others` too.
fn records_of(planet: &str, others: &[String], port: &str) -> String {
    let site = site_name(planet);
    let sites: Vec<&String> = std::iter::once(&site).chain(others).collect();
    let mut text = format!(
        "schema = 1\n\n[[records]]\nrecord = {planet:?}\n[records.fields]\nsites = {sites:?}\n\n[[records]]\nrecord = {site:?}\n[records.fields]\nmodule = {port:?}\nlandings = [\n"
    );
    for [x, y] in landings() {
        let _ = writeln!(
            text,
            "    {{ at = [{x:.1}, {y:.1}, 0.0], facing_deg = 0.0 }},"
        );
    }
    text.push_str("]\n");
    text
}

/// An area that a program has beside the ports, such as the space stage of the game.
#[derive(Clone, Copy)]
pub struct Area<'a> {
    /// The planet or the station that the area belongs to. It has no port.
    pub planet: &'a str,
    /// The owner of its records, and the records as TOML.
    pub owner: &'a str,
    pub records: &'a str,
}

/// What a program knows of vehicles and star systems.
pub struct Content<'a> {
    pub records: ContentRecords,
    pub vehicles: &'a VehicleModels,
    pub space: &'a SpacePlugins,
    /// Only the space stage has one.
    pub area: Option<Area<'a>>,
}

/// Makes ports from the records of a program.
pub struct Ports {
    prefix: &'static str,
    print: u64,
    planets: Vec<String>,
    anims: Arc<AnimTable>,
    vehicles: Arc<VehicleCatalog>,
    stars: Arc<UniverseCatalog>,
    factions: Arc<FactionCatalog>,
    animations: Arc<AnimCatalog>,
}

impl Ports {
    /// The ports of the space stage when `content` has an area, and otherwise those of a server
    /// without the files of a game. The characters move by the times in `anims`.
    pub fn new(content: Content<'_>, anims: Arc<AnimTable>) -> Result<Self, String> {
        let prefix = match content.area {
            Some(_) => AREA_PREFIX,
            None => PREFIX,
        };
        Self::of(prefix, content, anims)
    }

    /// The ports of a server whose ships can also land in the areas of KOTOR.
    pub fn beside_areas(content: Content<'_>, anims: Arc<AnimTable>) -> Result<Self, String> {
        let content = Content {
            area: None,
            ..content
        };
        Self::of(GAME_PREFIX, content, anims)
    }

    fn of(
        prefix: &'static str,
        content: Content<'_>,
        anims: Arc<AnimTable>,
    ) -> Result<Self, String> {
        let says = |problems: Vec<RecordProblem>| list_problems(&problems);
        let print = fingerprint(&content.records)?;
        let mut planets = planets(&content.records)?;
        planets.retain(|planet| content.area.is_none_or(|area| area.planet != planet));
        let mut own = Vec::new();
        if prefix == PREFIX {
            // This server has no files of a game.
            own = parse_record_toml(&without_landings(&content.records), OWNER)?;
        }
        for planet in &planets {
            let port = name(prefix, InternId::of(planet), print);
            let record = content.records.get(&RecordId::parse(planet)?);
            let fields = record.map(|record| record.json()).transpose()?;
            let others = fields
                .as_ref()
                .and_then(|fields| fields["sites"].as_array());
            let others = others.into_iter().flatten();
            let others: Vec<String> = others
                .filter_map(|site| site.as_str().map(str::to_string))
                .collect();
            let text = records_of(planet, &others, &port);
            own.extend(parse_record_toml(&text, OWNER)?);
        }
        let mut changes = vec![(OWNER.to_string(), own)];
        if let Some(area) = content.area {
            let records = parse_record_toml(area.records, area.owner)?;
            changes.push((area.owner.to_string(), records));
        }
        let records = content.records.with(&changes)?;
        let vehicles = content_catalog::vehicles(&records, content.vehicles).map_err(says)?;
        let none = GeneratedGalaxies::default();
        let stars = content_catalog::universe(&records, &vehicles, content.space, &none);
        let stars = stars.map_err(says)?;
        let factions = faction_builtin::catalog(&records).map_err(says)?;
        let animations = record::animations(&records).map_err(says)?;
        Ok(Self {
            prefix,
            print,
            planets,
            anims,
            vehicles: Arc::new(vehicles),
            stars: Arc::new(stars),
            factions: Arc::new(factions),
            animations: Arc::new(animations),
        })
    }

    /// The records of the planets, the moons and the stations with a port, in the order of
    /// their names.
    pub fn planets(&self) -> &[String] {
        &self.planets
    }

    pub fn vehicles(&self) -> &Arc<VehicleCatalog> {
        &self.vehicles
    }

    /// The star systems with the ports in them.
    pub fn stars(&self) -> &Arc<UniverseCatalog> {
        &self.stars
    }

    /// The port on `planet`.
    pub fn level(&self, planet: &str) -> Level {
        let name = name(self.prefix, InternId::of(planet), self.print);
        let ground = BoxWorld::floor(GROUND_M, 0.0, THICK_M);
        self.with_records(Level::new(&name, Arc::new(ground), Arc::clone(&self.anims)))
    }

    /// `level` with the vehicles, the star systems, the factions and the animations of this
    /// world.
    pub fn with_records(&self, level: Level) -> Level {
        level
            .with_vehicles(Arc::clone(&self.vehicles))
            .with_universe(Arc::clone(&self.stars))
            .with_faction_records(Arc::clone(&self.factions))
            .with_animations(Arc::clone(&self.animations))
    }
}

/// The port with the name `port`, made from the records of a player's game. The area in `content`
/// counts only for a port of the space stage.
pub fn port_of(
    mut content: Content<'_>,
    port: &str,
    anims: Arc<AnimTable>,
) -> Result<Level, PortError> {
    let (prefix, planet, print) = parts(port).ok_or(PortError::NoPlanet)?;
    if prefix != AREA_PREFIX {
        content.area = None;
    }
    let own = fingerprint(&content.records).map_err(PortError::Records)?;
    if own & BITS != print {
        return Err(PortError::OtherRecords);
    }
    let ports = Ports::of(prefix, content, anims).map_err(PortError::Records)?;
    let is_meant = |id: &&String| InternId::of(id).0 & BITS == planet;
    let planet = ports.planets().iter().find(is_meant);
    Ok(ports.level(planet.ok_or(PortError::NoPlanet)?))
}
