//! The records of space, in the form that a mod writes them.

use std::collections::BTreeMap;

use record_types::{FromRecord, Shape, ShownText, Value, choice, record};
use sim_core::{GravityField, Medium};
use vehicle_api::records::{AreaDoor, ModelRecord};

/// The kind in the id of a galaxy's record (`kjk.space:galaxy/frontier`).
pub const GALAXY: &str = "galaxy";
/// The kind in the id of the record of a star system.
pub const SYSTEM: &str = "system";
/// The kind in the id of the record of a star, a planet, a moon, a belt or a
/// ring.
pub const BODY: &str = "body";
/// The kind in the id of a station's record.
pub const STATION: &str = "station";
/// The kind in the id of the record of a place where an area is.
pub const SITE: &str = "site";
/// The kind in the id of the record of a way between two star systems.
pub const LANE: &str = "lane";
/// The kind in the id of the record of a docking port.
pub const PORT: &str = "port";
/// The kind in the id of the record of a point of interest.
pub const POI: &str = "poi";
/// The kind in the id of the record of a sky.
pub const LOOK: &str = "look";
/// The kind in the id of the record that says how ships travel.
pub const TRAVEL: &str = "travel";

/// The kind in the id of the record of something that ships trade.
pub const GOOD: &str = "good";
/// The kind in the id of the record of what a place buys and sells.
pub const MARKET: &str = "market";
/// The kind in the id of the record that says how trade works.
pub const ECONOMY: &str = "economy";
/// The kind in the id of the record of ships that fly on their own.
pub const TRAFFIC: &str = "traffic";

/// The kinds of records that this crate reads, each with its schema.
pub fn schemas() -> [(&'static str, Shape); 14] {
    [
        (GALAXY, GalaxyRecord::shape()),
        (SYSTEM, SystemRecord::shape()),
        (BODY, BodyRecord::shape()),
        (STATION, StationRecord::shape()),
        (SITE, SiteRecord::shape()),
        (LANE, LaneRecord::shape()),
        (PORT, PortRecord::shape()),
        (POI, PoiRecord::shape()),
        (LOOK, LookRecord::shape()),
        (TRAVEL, ModelRecord::shape()),
        (GOOD, GoodRecord::shape()),
        (MARKET, MarketRecord::shape()),
        (ECONOMY, ModelRecord::shape()),
        (TRAFFIC, TrafficRecord::shape()),
    ]
}

record! {
    /// A galaxy, which is what a campaign or a project plays in.
    pub struct GalaxyRecord {
        /// The name that the player reads.
        name: ShownText,
        /// The generator that fills the galaxy with systems that no record
        /// describes. A galaxy without one has only the systems of the records.
        generator: Option<String> = None,
        /// The version of the generator. A save keeps the version that it began
        /// with.
        generator_version: u32 = 1,
        /// The number that the generator starts from. Another number makes
        /// another galaxy.
        seed: u32 = 0,
        /// How ships travel in the galaxy: a record of the kind `travel`.
        travel: Option<String> = None,
        /// How the markets of the galaxy make their prices and what traders do: a record
        /// of the kind `economy`.
        economy: Option<String> = None,
        /// What people have in the star systems that the generator makes.
        settled: Option<SettledRecord> = None,
        /// The game has only this galaxy. All star systems that are in no galaxy with this field
        /// are left out, with everything in them. A project with a galaxy of its own sets it.
        replaces_others: bool = false,
    }
}

choice! {
    /// A place that a generator makes and where people can live.
    pub enum SettledPlace {
        Planet = "planet",
        Moon = "moon",
        Station = "station",
    }
}

record! {
    /// What people have in the star systems that a generator makes. Each entry has a name that
    /// the galaxy chooses. A new entry changes nothing at the places that a game has already.
    pub struct SettledRecord {
        /// The areas where ships can land.
        areas: BTreeMap<String, SettledAreaRecord> = BTreeMap::new(),
        /// The markets. A place has at most one, which is the first one by name.
        markets: BTreeMap<String, SettledMarketRecord> = BTreeMap::new(),
        /// Ships that fly on their own. Each sector with enough markets has them, and they fly
        /// between all of its markets. The field `places` is left out.
        traffic: BTreeMap<String, TrafficRecord> = BTreeMap::new(),
    }
}

record! {
    /// An area that some of the generated places have.
    pub struct SettledAreaRecord {
        /// Which kinds of places can have it.
        on: Vec<SettledPlace> = vec![SettledPlace::Planet, SettledPlace::Moon],
        /// How many of these places have it, from 0 to 1.
        share: f32 = 0.2,
        /// The area. Each place has a copy of its own (`copy`).
        site: SiteRecord,
    }
}

record! {
    /// A market that some of the generated places have.
    pub struct SettledMarketRecord {
        /// Which kinds of places can have it.
        on: Vec<SettledPlace> = vec![SettledPlace::Station],
        /// How many of these places have it, from 0 to 1.
        share: f32 = 1.0,
        /// The goods, each under a name that the market chooses.
        goods: BTreeMap<String, ShelfRecord>,
    }
}

record! {
    /// A star system.
    pub struct SystemRecord {
        /// The name that the player reads.
        name: ShownText,
        /// The galaxy that the system is in. A system without one is in the game as long as no
        /// galaxy has the field `replaces_others`.
        galaxy: Option<String> = None,
        /// Where the system is in its galaxy, in kilometres.
        galaxy_km: [i64; 3],
        /// The stars of the system. The first one lights it.
        stars: Vec<String>,
        /// The sky of the system.
        look: Option<String> = None,
    }
}

choice! {
    /// What kind of thing a body is.
    pub enum BodyKind {
        Star = "star",
        Planet = "planet",
        Moon = "moon",
        /// Rocks around a star. A belt is only drawn.
        Belt = "belt",
        /// Rocks around a planet. A ring is only drawn.
        Ring = "ring",
    }
}

record! {
    /// A star, a planet, a moon, a belt or a ring.
    pub struct BodyRecord {
        /// The name that the player reads.
        name: ShownText,
        /// What kind of thing it is.
        kind: BodyKind,
        /// The body that it goes around. The stars that a system lists need
        /// none.
        parent: Option<String> = None,
        /// From the middle to the surface, in kilometres. For a belt and a ring
        /// it is the distance from the middle of the parent to the middle of the
        /// rocks.
        radius_km: f64,
        /// How wide a belt or a ring is, from its inner edge to its outer one, in
        /// kilometres. With 0 it is 40% of its radius. Other bodies have no width.
        width_km: f64 = 0.0,
        /// Ships that are closer than this to the middle of the body move along
        /// with it. The distance is in kilometres.
        space_radius_km: f64 = 0.0,
        /// How the body goes around its parent.
        orbit: Option<OrbitRecord> = None,
        /// Where the body is from its parent when it has no orbit, in
        /// kilometres.
        at_km: [f64; 3] = [0.0; 3],
        /// How the body turns.
        spin: Option<SpinRecord> = None,
        /// The areas on the body that a player can reach.
        sites: Vec<String> = Vec::new(),
        /// The rows of `planetary.2da` that this place has on the galaxy map of the games. The
        /// map shows the name, the model and the picture of the table. When a mod writes them
        /// into the records, it shows those of the records.
        map_rows: Vec<u8> = Vec::new(),
        /// The surface, the air and the light of the body.
        look: Option<String> = None,
    }
}

record! {
    /// A circle around the parent.
    pub struct OrbitRecord {
        /// From the middle of the parent, in kilometres.
        radius_km: f64,
        /// How long one round takes, in days of 24 hours. With 0 the body stands
        /// still on its orbit.
        period_days: f64 = 0.0,
        /// Where on the circle the body starts, in degrees.
        phase_deg: f64 = 0.0,
        /// How far the circle leans out of the plane of the system, in degrees.
        tilt_deg: f64 = 0.0,
        /// The direction around which the circle leans, in degrees from the X
        /// axis.
        node_deg: f64 = 0.0,
    }
}

record! {
    /// How a body turns around itself.
    pub struct SpinRecord {
        /// How long one turn takes, in hours. With 0 it does not turn.
        period_h: f64 = 0.0,
        /// How far the axis leans, in degrees.
        tilt_deg: f64 = 0.0,
        /// How far the body has turned at the start, in degrees.
        phase_deg: f64 = 0.0,
    }
}

record! {
    /// A space station.
    pub struct StationRecord {
        /// The name that the player reads.
        name: ShownText,
        /// The body that the station goes around.
        parent: String,
        /// The record of the vehicle that the station is. A station without one
        /// cannot be seen or reached in space.
        vehicle: Option<String> = None,
        /// The ship that waits for players who begin a game at this station: a record of the kind
        /// `vehicle`. Without it a courier waits there.
        first_ship: Option<String> = None,
        /// The faction that the crew of the station fights for: a row of the game's
        /// `repute.2da`. The guns of a station without one fire at nobody.
        faction: Option<u8> = None,
        /// Ships that are closer than this move along with the station. The
        /// distance is in kilometres.
        space_radius_km: f64 = 100.0,
        /// How the station goes around its parent.
        orbit: Option<OrbitRecord> = None,
        /// Where the station is from its parent when it has no orbit, in
        /// kilometres.
        at_km: [f64; 3] = [0.0; 3],
        /// How the station is turned: yaw, pitch and roll in degrees.
        turn_deg: [f32; 3] = [0.0; 3],
        /// The areas inside the station.
        sites: Vec<String> = Vec::new(),
        /// The rows of `planetary.2da` that this place has on the galaxy map of the games. The
        /// map shows the name of the table. When a mod writes a name into the records, it shows
        /// that one.
        map_rows: Vec<u8> = Vec::new(),
    }
}

choice! {
    /// What kind of area a site is.
    pub enum SiteKind {
        /// A module of a game or of a mod.
        Module = "module",
        /// A map that was made in the Studio.
        Map = "map",
    }
}

choice! {
    /// What the area of a site is filled with.
    pub enum SiteMedium {
        /// Air, as in every area of the KOTOR games.
        Air = "air",
        /// Nothing, as on a moon without air.
        Vacuum = "vacuum",
        /// Water, as at the bottom of a sea.
        Water = "water",
    }
}

impl From<SiteMedium> for Medium {
    fn from(medium: SiteMedium) -> Self {
        match medium {
            SiteMedium::Air => Self::Air,
            SiteMedium::Vacuum => Self::Vacuum,
            SiteMedium::Water => Self::Water,
        }
    }
}

choice! {
    /// How a ship comes down to a site.
    pub enum TransitionKind {
        /// The loading screen shows until the area is there.
        Loading = "loading",
        /// The area is loaded while the descent is shown. When the area is not there after
        /// `least_ms`, the loading screen shows.
        Masked = "masked",
        /// The ship flies down without a break. No version of kjk can do this
        /// yet.
        Seamless = "seamless",
    }
}

record! {
    /// A place on a body or in a station where an area is.
    pub struct SiteRecord {
        /// The name that the player reads. A site without one shows the name of
        /// its body or its station.
        name: ShownText = ShownText::default(),
        /// What kind of area it is.
        kind: SiteKind = SiteKind::Module,
        /// The area: the name of the module or of the map.
        module: String,
        /// Several places can look the same and still be different ones. Each of them then has
        /// the same `module` and another name here. What happens in one of them does not
        /// happen in the others.
        copy: Option<String> = None,
        /// The tag of the waypoint where the party arrives. Without one the
        /// party arrives where the area begins.
        waypoint: Option<String> = None,
        /// How a ship comes down to it.
        transition: TransitionKind = TransitionKind::Loading,
        /// How long the way down or up takes at least, in milliseconds. A masked descent is
        /// shown for that long.
        least_ms: u32 = 0,
        /// Where on the body it is: the latitude and the longitude in degrees.
        at_deg: [f32; 2] = [0.0; 2],
        /// The places where ships land. Every ship there needs one for itself, and a ship
        /// that finds none waits above the area. Nobody can fly down to a site without
        /// such a place.
        landings: Vec<LandingRecord> = Vec::new(),
        /// The ships that the story of the game has here. The area shows them itself.
        story_ships: Vec<StoryShipRecord> = Vec::new(),
        /// Whether a port of a station into this site stays open while the ships of the story are
        /// somewhere else. Without it, a port into a site with `story_ships` and without
        /// `landings` is open only while one of these ships is there.
        port_stays_open: bool = false,
        /// How the galaxy map of KOTOR offers the site. The map does not show a
        /// site without it.
        galaxy_map: Option<MapEntryRecord> = None,
        /// How strong the gravity of the area is. 1 is that of the KOTOR games.
        gravity: f32 = 1.0,
        /// What the area is filled with. A vehicle there uses its handling record for it.
        medium: SiteMedium = SiteMedium::Air,
    }
}

impl SiteRecord {
    /// How things fall in the area.
    pub fn gravity_field(&self) -> GravityField {
        GravityField::Uniform {
            thousandths: (self.gravity * 1_000.0).round() as u16,
        }
    }
}

record! {
    /// A place in an area where a ship lands.
    pub struct LandingRecord {
        /// The ground under the middle of the ship, in metres of the area.
        at: [f32; 3],
        /// Where the ship looks, in degrees to the left of the area's X axis.
        facing_deg: f32 = 0.0,
    }
}

record! {
    /// A ship that the story of a game has at a site while a global variable of its scripts has
    /// a certain number. A campaign with flights then has this ship.
    pub struct StoryShipRecord {
        /// The ship: a record of the kind `vehicle`.
        ship: String,
        /// The name of the global variable that says where the ship is.
        global: String,
        /// The number of the variable while the ship is here.
        is: i32,
    }
}

record! {
    /// How the galaxy map of KOTOR offers a site.
    pub struct MapEntryRecord {
        /// Where the middle of the site's button is on the map: from the left and
        /// from the top, from 0 to 1.
        at: [f32; 2],
        /// The text that the map shows under the name.
        description: ShownText = ShownText::default(),
        /// A global variable of the game's scripts. The map offers the site only
        /// when the variable is true, or a number other than 0.
        needs_global: Option<String> = None,
        /// A script that runs when the player goes there. The party then stays
        /// where it is until the script takes it away. Without a script the area
        /// is loaded at once.
        script: Option<String> = None,
        /// The movies that play before the area is loaded.
        movies: Vec<String> = Vec::new(),
    }
}

choice! {
    /// What kind of way it is.
    pub enum LaneKind {
        /// A pair of gates that a ship flies into. A ship needs no jump drive for it.
        Gate = "gate",
        /// A lane of hyperspace. A ship can follow it however far its drive reaches.
        Lane = "lane",
        /// A route that ships know. It has to be within the range of the ship's drive.
        Route = "route",
    }
}

record! {
    /// A way between two star systems.
    pub struct LaneRecord {
        /// The name that the player reads.
        name: ShownText = ShownText::default(),
        /// What kind of way it is.
        kind: LaneKind = LaneKind::Lane,
        /// Where it begins: a system, a body or a station.
        from: String,
        /// Where it ends: a system, a body or a station.
        to: String,
        /// Whether ships can only go from the first place to the second one.
        one_way: bool = false,
        /// How long a ship takes, in seconds. With 0 the ship and its drive
        /// decide.
        time_s: u32 = 0,
        /// How likely it is that something pulls a ship out of its jump on this way, in
        /// thousandths. It counts once for each part of the jump, and the travel rules
        /// say how many parts a jump has.
        danger_thousandths: u16 = 0,
        /// The fight that waits for a ship that was pulled out of its jump: a record of
        /// the kind `encounter`.
        ambush: Option<String> = None,
    }
}

record! {
    /// A docking port of a station that leads to an area.
    pub struct PortRecord {
        /// The station that has the port.
        station: String,
        /// The hardpoint of the station's vehicle that the port is.
        hardpoint: String,
        /// The site that a character comes to through the port.
        site: Option<String> = None,
        /// The tag of a door or a waypoint in that area. People come in there as they do in the
        /// game.
        door: Option<String> = None,
        /// The place on the floor of that area where people come in, in metres. A port has either
        /// `door` or `at`. Without both of them people come in where the area begins.
        at: Option<[f32; 3]> = None,
        /// The direction in which people come in at `at`, in degrees. 0 is along the X axis of the
        /// area, and 90 is along its Y axis.
        facing_deg: f32 = 0.0,
    }
}

impl PortRecord {
    /// Where people come into the area through the port.
    pub fn way_in(&self) -> AreaDoor {
        AreaDoor {
            module: None,
            tag: self.door.clone(),
            at: self.at,
            facing_deg: self.facing_deg,
        }
    }
}

record! {
    /// A point of interest, such as a wreck or a place for an ambush. Ships can fly and
    /// jump there like to a station.
    pub struct PoiRecord {
        /// The name that the player reads.
        name: ShownText,
        /// The body that it goes around.
        parent: String,
        /// What it is. A mod chooses the words, and its `EncounterProvider` can look for them.
        what: String = String::new(),
        /// How it goes around its parent.
        orbit: Option<OrbitRecord> = None,
        /// Where it is from its parent when it has no orbit, in kilometres.
        at_km: [f64; 3] = [0.0; 3],
        /// A ship that is closer than this is there, and it moves along with the place.
        /// The distance is in kilometres.
        radius_km: f64 = 50.0,
        /// How far from the place a flight or a jump to it ends, in kilometres. Without this
        /// number the travel rules of the galaxy decide. Small things are too far away to be
        /// there yet at the usual distance.
        arrive_km: Option<f64> = None,
        /// The ships that are there: a record of the kind `encounter` that takes the place
        /// of no fight in a module. What happens to them stays that way.
        encounter: Option<String> = None,
        /// The things that are there and that nobody flies, such as cargo capsules, mines or
        /// asteroids. Each group has a name of its own. What is destroyed or used up stays gone.
        objects: BTreeMap<String, ObjectsRecord> = BTreeMap::new(),
        /// After so many hours without a player at the place, everything is there again as
        /// in the beginning. Without this number it never happens a second time.
        again_h: Option<f32> = None,
    }
}

record! {
    /// Things of one kind at a point of interest.
    pub struct ObjectsRecord {
        /// The record of the kind `object`.
        object: String,
        /// How many of them there are, from 1 to 128. All groups of a point of interest together
        /// can have 128.
        count: u8 = 1,
        /// Where they are, in metres from the middle of the point of interest.
        at_m: [f32; 3] = [0.0; 3],
        /// How far they are scattered around that place along each axis, in metres. The places
        /// are random. With 0 all of them are at one place, so more than one object needs a
        /// number here.
        spread_m: f32 = 0.0,
        /// How they are turned: yaw, pitch and roll in degrees. Objects that are scattered are
        /// turned at random as well.
        turn_deg: [f32; 3] = [0.0; 3],
    }
}

record! {
    /// Something that markets sell and that ships carry.
    pub struct GoodRecord {
        /// The name that the player reads.
        name: ShownText,
        /// What one unit usually costs, in credits.
        price: u32,
    }
}

record! {
    /// What a body or a station buys and sells.
    pub struct MarketRecord {
        /// The body or the station.
        at: String,
        /// The goods, each under a name that the market chooses.
        goods: BTreeMap<String, ShelfRecord>,
    }
}

record! {
    /// One of the goods of a market.
    pub struct ShelfRecord {
        /// A record of the kind `good`.
        good: String,
        /// How many units there are at the start.
        stock: u32 = 0,
        /// How many units the market has room for.
        most: u32,
        /// How many units the place makes in an hour. With a number below 0 it uses so
        /// many up.
        per_hour: i32 = 0,
    }
}

choice! {
    /// What ships that fly on their own do.
    pub enum TrafficWork {
        /// They carry goods from one market to another.
        Trade = "trade",
        /// They fly from place to place and attack their enemies there.
        Patrol = "patrol",
        /// They wait at a place for others and attack them.
        Raid = "raid",
    }
}

record! {
    /// Ships that fly between the places of a galaxy on their own, also where no player
    /// is.
    pub struct TrafficRecord {
        /// The name that the player reads.
        name: ShownText,
        /// What the ships do.
        does: TrafficWork = TrafficWork::Trade,
        /// How many groups of ships there are.
        fleets: u16,
        /// A record of the kind `vehicle` or `loadout`.
        ship: String,
        /// How many ships are in each group.
        count: u8 = 1,
        /// The AI pilot of each ship: a record of the kind `pilot`.
        pilot: String = "kjk.vehicles:pilot/regular".into(),
        /// How the ships of a group fly together: a record of the kind `formation`.
        formation: String = "kjk.vehicles:formation/arrowhead".into(),
        /// The faction of the ships: a row of the game's `repute.2da`.
        faction: u8 = 5,
        /// The bodies and the stations between which the ships fly. A trader needs a
        /// market at each of them.
        places: Vec<String> = Vec::new(),
        /// How many units of goods each ship carries at most.
        hold: u32 = 100,
        /// How many credits each group has at the start.
        credits: u32 = 5_000,
        /// How long the ships stay at a place, in seconds. Each time it is between half
        /// as long and half as long again.
        stay_s: f32 = 120.0,
        /// How long it takes until a new group comes when all ships of one are lost, in
        /// seconds. When only some of them are lost, a group gets one ship again after about
        /// as long at a place. With 0 none comes.
        again_s: f32 = 1_800.0,
        /// How likely it is that a group that waits outside of a place attacks an enemy
        /// that comes past there, from 0 to 1. Traders attack nobody.
        meets: f32 = 0.5,
        /// How many hours it takes the crews to repair a hull of which nothing was left.
        /// With 0 they repair nothing.
        repair_h: f32 = 6.0,
        /// The ships fly from the start of the game on. Without this they begin when a
        /// player comes into one of their star systems for the first time.
        always: bool = false,
    }
}

record! {
    /// How a system or a body looks.
    pub struct LookRecord {
        /// The model that the galaxy map shows.
        model: Option<String> = None,
        /// The picture on the galaxy map.
        icon: Option<String> = None,
        /// The colour of the surface, or of the light of a star: red, green and
        /// blue from 0 to 1.
        color: [f32; 3] = [1.0; 3],
        /// A second colour of the surface, for bands, continents and clouds.
        second_color: [f32; 3] = [1.0; 3],
        /// How strong the light of a star is at the planet that people live on.
        /// With 1 it is as bright as the sun is above the air of the Earth.
        light: f32 = 1.0,
        /// The colour of the air around a planet.
        air_color: [f32; 3] = [0.0; 3],
        /// How high the air reaches above the surface, in kilometres. With 0
        /// there is none.
        air_km: f32 = 0.0,
        /// The colour of the clouds of gas between the stars in the sky of a
        /// system.
        haze_color: [f32; 3] = [0.0; 3],
        /// How many stars the sky of a system has. The most is 20,000.
        stars: u32 = 4000,
    }
}

/// The look of a system or a body whose record names none.
impl Default for LookRecord {
    fn default() -> Self {
        let empty = Value::Object(Default::default());
        Self::read(&empty, "").expect("every field of a look has a default")
    }
}
