//! The records of space, in the form that a mod writes them.

use record_types::{FromRecord, Shape, ShownText, Value, choice, record};
use vehicle_api::records::ModelRecord;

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

/// The kinds of records that this crate reads, each with its schema.
pub fn schemas() -> [(&'static str, Shape); 10] {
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
    }
}

record! {
    /// A star system.
    pub struct SystemRecord {
        /// The name that the player reads.
        name: ShownText,
        /// The galaxy that the system is in. A system without one is in every
        /// galaxy that no other mod shuts it out of.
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
    /// How a ship comes down to a site.
    pub enum TransitionKind {
        /// The loading screen shows until the area is there.
        Loading = "loading",
        /// The area is loaded while the descent is shown.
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
        /// The tag of the waypoint where the party arrives. Without one the
        /// party arrives where the area begins.
        waypoint: Option<String> = None,
        /// How a ship comes down to it.
        transition: TransitionKind = TransitionKind::Loading,
        /// How long a masked descent is shown at least, in milliseconds.
        least_ms: u32 = 0,
        /// Where on the body it is: the latitude and the longitude in degrees.
        at_deg: [f32; 2] = [0.0; 2],
        /// The places where ships land. Every ship there needs one for itself, and a ship
        /// that finds none waits above the area. Nobody can fly down to a site without
        /// such a place.
        landings: Vec<LandingRecord> = Vec::new(),
        /// How the galaxy map of KOTOR offers the site. The map does not show a
        /// site without it.
        galaxy_map: Option<MapEntryRecord> = None,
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
        /// A pair of gates that a ship flies into.
        Gate = "gate",
        /// A lane of hyperspace.
        Lane = "lane",
        /// A route for ships that jump on their own.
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
        /// The tag of the door or the waypoint in that area.
        door: Option<String> = None,
    }
}

record! {
    /// A point of interest, such as a wreck or a place for an ambush.
    pub struct PoiRecord {
        /// The name that the player reads.
        name: ShownText,
        /// The body that it goes around.
        parent: String,
        /// What it is. A mod chooses the words and looks for them.
        what: String = String::new(),
        /// How it goes around its parent.
        orbit: Option<OrbitRecord> = None,
        /// Where it is from its parent when it has no orbit, in kilometres.
        at_km: [f64; 3] = [0.0; 3],
        /// A ship that is closer than this is there. The distance is in
        /// kilometres.
        radius_km: f64 = 10.0,
    }
}

record! {
    /// How a system or a body looks.
    pub struct LookRecord {
        /// The texture of the surface or of the sky.
        texture: Option<String> = None,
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
