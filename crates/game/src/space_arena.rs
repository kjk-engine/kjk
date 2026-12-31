//! The space stage (`kjk play --stage space`): a landing pad in open space, to
//! fly the ships of kjk and of mods.
//!
//! The pad is an area of the station that the stage is beside. A host whose universe has
//! open space lets ships take off from it and land on its field (`kjk net host-space`).
//!
//! The player stands on the pad beside a courier, or beside the ship that the records of the
//! station name ([`crafts_in`]). A waystation with two dock
//! ports is 600 m away. The console's `vehicle` command calls more ships, and
//! enemies when it names a pilot. The stage runs as the arena does (`arena`): its
//! Jedi, its keys, and the same rules for who goes down.
//!
//! The stage is beside a station of a star system in the records, and its sky
//! shows that system (`space_sky`). A mod that changes the system changes the sky.
//! In a project with a galaxy of its own the stage is beside a station of that galaxy
//! ([`station_in`]).

use std::collections::BTreeMap;
use std::sync::Arc;

use asset_odyssey::texture::TextureIr;
use bevy::math::{DMat3, DQuat, DVec3};
use collision::nav::NavMesh;
use collision::{Brush, BrushWorld, Ground, Surface};
use sim::{InternId, LevelCraft};
use space_api::UniverseCatalog;
use vehicle_api::{VehicleCatalog, VehicleDef};

use crate::installs::Install;
use crate::space_sky::{Body, Look};
use crate::space_view::{self, FAR, SHADE, SKY_HALF};
use crate::viewer::LoadedScene;

/// The stage's level name.
pub const NAME: &str = "space";

/// Where the player starts, in metres, and the way the player faces.
pub const SPAWN: [f32; 3] = [6.5, 4.4, 0.0];
pub const YAW: f32 = -90.0;

/// The pad: its two corners. Its top is where the player walks. The courier
/// floats beside it, so the pad begins where the ship's side ends.
const PAD: [[f32; 3]; 2] = [[1.0, 3.3, -1.5], [22.0, 20.0, 0.0]];

/// The field beside the pad where ships from space land: its two corners. Its top is level with
/// the pad.
const FIELD: [[f32; 3]; 2] = [[22.0, -22.0, -1.5], [82.0, 46.0, 0.0]];

/// The middles of the landing places on the field, and the way that a ship on them faces.
pub const LANDINGS: [[f32; 2]; 4] = [[38.0, -6.0], [66.0, -6.0], [38.0, 30.0], [66.0, 30.0]];
const LANDED_DEG: f32 = 90.0;

/// How high the kerb along the far edges of the pad is, and how thick.
const KERB: [f32; 2] = [1.1, 0.3];

/// `surfacemat.2da`'s metal row.
const METAL: u16 = 10;

/// Under this height a body that fell from the pad dies, and comes back on it.
const FALLEN: f32 = -80.0;

/// The courier's middle. The floor inside of it is level with the pad.
const COURIER: [f64; 3] = [0.0, 0.0, 1.0];

/// The waystation's middle. Its front dock port looks at the pad's side.
const STATION: [f64; 3] = [420.0, -430.0, 60.0];

/// How far the pad leans against the plane of the planets, in degrees. The star
/// is that high over the pad.
const LEAN_DEG: f32 = 28.0;

/// The station that the stage is beside in the galaxy of kjk.
const BESIDE: &str = "kjk.space:station/halvane_waystation";

/// The vehicle that is the station beside the pad.
const WAYSTATION: &str = "kjk.vehicles:vehicle/waystation";

/// The stage as an area of the station, and whose record that is.
pub const SITE: &str = "kjk.stage:site/space";
pub const OWNER: &str = "kjk.stage";

/// The brushes of the pad.
pub fn collision() -> BrushWorld {
    let [low, high] = PAD;
    let [tall, thick] = KERB;
    let brushes = [
        (low, high),
        (FIELD[0], FIELD[1]),
        // The far side, and the short side beside the ship. The side along the ship and the
        // one to the field are open.
        ([low[0], high[1] - thick, 0.0], [high[0], high[1], tall]),
        ([low[0], low[1] + 4.0, 0.0], [low[0] + thick, high[1], tall]),
    ];
    (brushes.into_iter()).fold(BrushWorld::new(), |world, (low, high)| {
        let mut brush = Brush::cuboid(low, high);
        brush.surface = Surface {
            material: METAL,
            ground: Ground::Metal,
        };
        world.with(brush)
    })
}

/// The pad and the field as a navigation mesh. The field is three rectangles, so that the
/// pad has a whole side in common with the middle one.
pub fn nav() -> NavMesh {
    let ([x0, y0, _], [x1, y1, _]) = (PAD[0], PAD[1]);
    let ([_, south, _], [east, north, _]) = (FIELD[0], FIELD[1]);
    let rectangles = [
        [x0, y0, x1, y1],
        [x1, south, east, y0],
        [x1, y0, east, y1],
        [x1, y1, east, north],
    ];
    let triangles: Vec<_> = rectangles
        .into_iter()
        .flat_map(|[x0, y0, x1, y1]| {
            let [a, b, c, d] = [[x0, y0, 0.0], [x1, y0, 0.0], [x1, y1, 0.0], [x0, y1, 0.0]];
            [[a, b, c], [a, c, d]]
        })
        .collect();
    NavMesh::build(&triangles, sim::walk::CLEARANCE * collision::UNIT)
}

/// Where the player comes in.
pub fn entry() -> sim::module::Spot {
    sim::module::Spot {
        position: SPAWN,
        yaw: YAW,
    }
}

/// The rules of the stage: those of the arena, with this stage's places.
pub fn rules() -> sim::arena::Rules {
    sim::arena::Rules {
        respawn: SPAWN,
        yaw: YAW,
        pit: FALLEN,
        ..crate::arena::rules()
    }
}

/// The ships that the stage starts with.
pub fn crafts() -> Vec<LevelCraft> {
    let craft = |name: &str, at, yaw_deg| LevelCraft {
        vehicle: InternId::of(name),
        at,
        yaw_deg,
        pilot: None,
        is_wreck: false,
    };
    vec![
        craft("kjk.vehicles:vehicle/courier", COURIER, 0.0),
        craft(WAYSTATION, STATION, 135.0),
    ]
}

/// The same in the galaxy `stars`. The station that the stage is beside can name another ship than
/// the courier (`first_ship`), so a project chooses the ship in which its players begin.
pub fn crafts_in(stars: &UniverseCatalog, vehicles: &VehicleCatalog) -> Vec<LevelCraft> {
    let mut crafts = crafts();
    let station = stars.station(beside_in(stars));
    let ship = station
        .and_then(|station| station.record.first_ship.as_deref())
        .and_then(|ship| vehicles.vehicle(InternId::of(ship)));
    if let Some(ship) = ship {
        crafts[0] = whole(ship);
    }
    crafts
}

/// How long the wreck of [`wreck`] stays, in milliseconds.
const WRECK_MS: u32 = 10_000;

/// The changes to the record of `ship` for a stage where it breaks up, as a file of records. It
/// has no rooms and no escape pods, because a wreck with rooms stays and its crew leaves in the
/// pods.
pub fn breaks_up(catalog: &VehicleCatalog, ship: &VehicleDef) -> String {
    let mut text = format!(
        "schema = 1\n\n[[records]]\nrecord = {:?}\n[records.fields]\nbreaks_up_ms = {WRECK_MS}\ninside = {{ clear = true }}\n[records.fields.loadout]\n",
        ship.name
    );
    for (place, part) in &ship.record.loadout {
        let is_pod = (catalog.part(InternId::of(part))).is_some_and(|part| part.pod.is_some());
        if is_pod {
            text += &format!("{place} = {{ clear = true }}\n");
        }
    }
    text
}

/// The ship `ship` beside the pad in the place of the courier, out of action.
pub fn wreck(ship: &VehicleDef) -> LevelCraft {
    let (_, [front, left, _]) = ship.bounds;
    // The side of the ship is where the pad begins, and the ship ends before the field.
    let along = f64::from(FIELD[0][0] - 2.0 - front).min(0.0);
    LevelCraft {
        vehicle: ship.id,
        at: [along, f64::from(PAD[0][1] - 0.1 - left), COURIER[2]],
        yaw_deg: 0.0,
        pilot: None,
        is_wreck: true,
    }
}

/// The ship `ship` in the same place, whole.
pub fn whole(ship: &VehicleDef) -> LevelCraft {
    LevelCraft {
        is_wreck: false,
        ..wreck(ship)
    }
}

/// Where the station of [`fleet`] is. It is 5 km ahead of the courier.
const FAR_STATION: [f64; 3] = [4_900.0, -950.0, 260.0];

/// How many ships [`fleet`] has when nobody says a number. The courier beside the pad is the 64th.
pub const FLEET: usize = 63;
/// The most ships that it can have. One cell has room for 300 crafts.
pub const MOST_FLEET: usize = 290;

/// The courier beside the pad, `ships` other ships ahead of it, and a station behind them. Every
/// eighth ship is a frigate, every fourth of the others is a freighter, and the rest are couriers.
/// Nobody flies them, so that two runs show the same picture. Eight ships are in a row, and each
/// row is farther away, wider and higher than the one before.
pub fn fleet(ships: usize) -> Vec<LevelCraft> {
    let [courier, station] = <[LevelCraft; 2]>::try_from(crafts())
        .unwrap_or_else(|_| unreachable!("the stage starts with a courier and a station"));
    let ahead = (0..ships.min(MOST_FLEET)).map(|nth| {
        let (row, column) = ((nth / 8) as f64, (nth % 8) as f64);
        let kind = match (nth % 8, nth % 4) {
            (7, _) => "kjk.vehicles:vehicle/frigate",
            (_, 3) => "kjk.vehicles:vehicle/freighter",
            _ => "kjk.vehicles:vehicle/courier",
        };
        let far = 260.0 + 230.0 * row;
        let wide = 0.16 * far + 40.0;
        // A frigate is 190 m long, so it is beside its row and over it.
        let [aside, over] = if column == 7.0 {
            [130.0, 90.0]
        } else {
            [0.0; 2]
        };
        LevelCraft {
            vehicle: InternId::of(kind),
            at: [
                far + 12.0 * column,
                (column - 3.5) * wide * 0.4 + aside,
                25.0 + 0.09 * far + 14.0 * ((nth * 5) % 7) as f64 + over,
            ],
            yaw_deg: 150.0 + 9.0 * column as f32,
            pilot: None,
            is_wreck: false,
        }
    });
    let station = LevelCraft {
        at: FAR_STATION,
        ..station
    };
    [courier]
        .into_iter()
        .chain(ahead)
        .chain([station])
        .collect()
}

/// The station that the stage is beside in the galaxy of kjk.
pub fn beside() -> InternId {
    InternId::of(BESIDE)
}

/// The station in `stars` that the stage is beside, with the id of its record.
///
/// It is the one in the galaxy of kjk when that is there. A project can have a galaxy that
/// replaces all others. The stage is then beside the waystation whose star system is closest to
/// the place `[0, 0, 0]` of the galaxy. So a project chooses the station where its players begin
/// by putting the star system there. Without a waystation it is the closest other station. Without
/// any station there is none.
pub fn station_in(stars: &UniverseCatalog) -> Option<&str> {
    if stars.place(beside()).is_some() {
        return Some(BESIDE);
    }
    let stations = stars.places().filter_map(|place| {
        let station = stars.station(place.id)?;
        let far = (stars.system(place.system)?.record.galaxy_km)
            .map(|km| i128::from(km) * i128::from(km))
            .iter()
            .sum::<i128>();
        let is_other = station.record.vehicle.as_deref() != Some(WAYSTATION);
        Some(((is_other, far), station.name.as_str()))
    });
    stations.min().map(|(_, name)| name)
}

/// The station whose area the stage is in `stars`.
pub fn beside_in(stars: &UniverseCatalog) -> InternId {
    let site = stars.site(InternId::of(SITE)).map(|site| site.of);
    site.or_else(|| station_in(stars).map(InternId::of))
        .unwrap_or_else(beside)
}

/// The stage as an area of a station.
pub struct Home {
    station: String,
    records: String,
}

impl Home {
    /// The stage beside its station in `stars`.
    pub fn in_stars(stars: &UniverseCatalog) -> Self {
        let station = station_in(stars).unwrap_or(BESIDE).to_string();
        // The station keeps the areas that it has already.
        let known = stars.station(InternId::of(&station));
        let areas = known.map_or(&[][..], |station| &station.record.sites);
        let records = site(&station, areas);
        Self { station, records }
    }

    /// The stage beside the ports of the planets.
    pub fn area(&self) -> server_port::Area<'_> {
        server_port::Area {
            planet: &self.station,
            owner: OWNER,
            records: &self.records,
        }
    }
}

/// The records that make the stage an area of `station` beside its `others`, with the landing
/// places of the stage.
fn site(station: &str, others: &[String]) -> String {
    let sites: Vec<&str> = std::iter::once(SITE)
        .chain(others.iter().map(String::as_str))
        .collect();
    let mut text = format!(
        "schema = 1\n\n[[records]]\nrecord = {station:?}\n[records.fields]\nsites = {sites:?}\n\n[[records]]\nrecord = {SITE:?}\n[records.fields]\nmodule = {NAME:?}\nlandings = [\n"
    );
    for [x, y] in LANDINGS {
        text += &format!("    {{ at = [{x:.1}, {y:.1}, 0.0], facing_deg = {LANDED_DEG:.1} }},\n");
    }
    text + "]\n"
}

/// The star systems of `install` with the stage as an area of the station, and with a port on
/// every other planet, moon and station. A mod can take every station out of the records. The
/// stage is then no area, and no ship can leave it.
pub fn universe(install: &Install, anims: Arc<sim::motion::AnimTable>) -> Arc<UniverseCatalog> {
    let ports = install.stage_ports(anims);
    ports.map_or_else(
        |why| {
            bevy::log::warn!("no ship can leave the space stage: {why}");
            install.universe()
        },
        |ports| Arc::clone(ports.stars()),
    )
}

/// How the axes of the stage are turned in the galaxy. The sky leans one way, so the stage
/// leans the other way.
fn turn() -> sim::DetQuat {
    let half = LEAN_DEG.to_radians() / 2.0;
    let [x, w] = [half.sin(), half.cos()].map(f64::from);
    sim::DetQuat::nearest([-x, 0.0, 0.0, w])
}

/// The frame of the stage as the first cell of a universe. It is an area, so the universe
/// makes the cells for the ships that leave it. The ships beside it float, as in space.
pub fn frame(cell: sim::CellId) -> sim::CellFrame {
    sim::CellFrame {
        rot: turn(),
        gravity: sim::CellKind::Space.gravity(),
        medium: sim::CellKind::Space.medium(),
        ..sim::CellFrame::root(cell)
    }
}

/// Where the stage is in the galaxy: beside the station whose sky it has, at the start of the
/// galaxy's time. `None` for every other level.
#[cfg(feature = "wasm-mods")]
pub fn in_galaxy(level: &sim::Level) -> Option<sim::InGalaxy> {
    in_the_sky(level.universe()).filter(|_| level.name() == NAME)
}

/// The place of the stage among the stars. There is none when a mod took every station out of the
/// records.
pub fn in_the_sky(stars: &UniverseCatalog) -> Option<sim::InGalaxy> {
    let beside = beside_in(stars);
    Some(sim::InGalaxy {
        spot: Some(space_api::Spot::In {
            system: stars.place(beside)?.system,
            at_mm: stars.place_mm(beside, 0)?,
        }),
        rot: turn(),
        galaxy_ms: 0,
    })
}

/// How high the body of [`near_body`] is over the horizon of the pad, in degrees.
const AHEAD_DEG: f64 = 15.0;

/// How far the viewer of [`near_body`] is above the plane of the planets, as a share of the way to
/// the body. A ring is seen from above then.
const ABOVE: f64 = 0.3;

/// A place that is `radii` radii of the body `body` away from its middle. The body is over the
/// horizon in the direction `yaw_deg` there, which is 90 for the Y axis. Seen from the body, the
/// star and the viewer are `turned_deg` degrees apart, so 0 shows the day side and 180 shows the
/// night side.
pub fn near_body(
    stars: &UniverseCatalog,
    body: InternId,
    (radii, turned_deg): (f64, f64),
    yaw_deg: f64,
) -> Option<sim::InGalaxy> {
    let system = stars.place(body)?.system;
    let radius_mm = stars.body(body)?.record.radius_km * 1e6;
    let middle = stars.place_mm(body, 0)?;
    // From inside of the body, its star is seen in the direction from which the light comes.
    let bodies = Body::all(stars, system, middle, 0)?;
    let star = bodies.iter().find_map(|body| match &body.look {
        Look::Sun(sun) => Some(sun.way.as_dvec3()),
        _ => None,
    });
    let star = star.unwrap_or(DVec3::X);
    let aside = DVec3::Z.cross(star).normalize_or(DVec3::Y);
    let (sin, cos) = turned_deg.to_radians().sin_cos();
    let to_viewer = (star * cos + aside * sin + DVec3::Z * ABOVE).normalize();
    let at = to_viewer * radii * radius_mm;
    let at_mm = std::array::from_fn(|axis| middle[axis] + at[axis] as i64);

    let ahead = -to_viewer;
    let right = ahead.cross(DVec3::Z).normalize_or(DVec3::X);
    let axes = DMat3::from_cols(right, ahead, right.cross(ahead));
    let turn = DQuat::from_mat3(&axes)
        * DQuat::from_rotation_x(-AHEAD_DEG.to_radians())
        * DQuat::from_rotation_z((90.0 - yaw_deg).to_radians());
    Some(sim::InGalaxy {
        spot: Some(space_api::Spot::In { system, at_mm }),
        rot: sim::DetQuat::nearest(turn.to_array()),
        galaxy_ms: 0,
    })
}

/// The stage as a scene: the pad, the sky at the start of the galaxy's time, and
/// the light of the star in it.
/// A mod can take every station out of the records. The sky is then missing.
pub fn scene(world: &BrushWorld, universe: &UniverseCatalog) -> LoadedScene {
    scene_at(world, universe, in_the_sky(universe))
}

/// The pad with the sky that is seen from `at`.
pub fn scene_at(
    world: &BrushWorld,
    universe: &UniverseCatalog,
    at: Option<sim::InGalaxy>,
) -> LoadedScene {
    let (pad, textures) = crate::course::model(world);
    let mut textures: BTreeMap<String, TextureIr> = textures.into_iter().collect();
    let sun = at.and_then(|at| space_view::sky(universe, Some(&at)).sun());
    // The planets are drawn over the box of the stars (`space_bodies`).
    let sky = at.map(|at| {
        let (sky, pictures) = space_view::stars(universe, Some(&at)).model(NAME, SKY_HALF);
        textures.extend(pictures);
        sky
    });
    let (sin, cos) = YAW.to_radians().sin_cos();
    let start = Some((SPAWN, [cos, sin]));
    let mut scene = crate::viewer_ja::level_scene(
        NAME.into(),
        pad,
        sky,
        Vec::new(),
        textures,
        start,
        Vec::new(),
    );
    // The landing pad has no lightmap, so marking it static would make
    // `odyssey.wesl` skip ambient and sun light and leave it black.
    scene.models[0].is_static = false;
    // Only the star shines, and a little light comes from the gas around.
    if sun.is_some() {
        (scene.lit, scene.sun, scene.ambient) = (true, sun, SHADE);
    }
    scene.sky_at = at;
    let look = format!("view_far = {FAR:.1}\n");
    scene.look = crate::look_file::Look::parse(&look).ok().map(Into::into);
    scene
}
