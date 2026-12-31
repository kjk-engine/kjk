//! The star systems of KOTOR and KOTOR 2 (`space_kotor`) compared with the installed
//! games. A planet has the name, the model and the picture of its row in
//! `planetary.2da`, and every area is there and has the name that its record gives. Every
//! landing place has ground, and the courier fits and stands on it.

use std::sync::Arc;

use collision::{Contents, Extents};
use fmt_odyssey::ResType;
use fmt_odyssey::gff::{Gff, GffValue};
use fmt_odyssey::twoda::TwoDa;
use kjk_game::made;
use kjk_game::profile::LoadedProfile;
use kjk_game::space_arena;
use kjk_game::stage::SessionAssets;
use kjk_game::ui_view::Ui;
use sim::probe::{Checks, check};
use sim::{LandingRoom, Level};
use space_api::records::{LandingRecord, SiteRecord};
use space_api::{ShownText, UniverseCatalog};
use ui::assets::GuiAssets;
use ui::bus::{BusValue, VehicleValues};
use ui::hud_layer::Frame;
use ui::over_play::{OverPlay, PlayState, Shown};
use ui::screen::Stack;
use ui::vm::{HudView, ViewModel};
use vfs::Game;
use vfs::profile::Profile;

/// The rows that no record has: the ships, and the rows that the games never use.
const NO_PLACE: [&str; 4] = ["ebon_hawk", "endar_spire", "leviathan", "peragus_tutorial"];

/// Runs the checks on the games that this machine has.
pub fn probes() -> Checks {
    let games = [
        ("the planets of KOTOR", Game::Kotor1),
        ("the planets of KOTOR 2", Game::Kotor2),
    ];
    (games.into_iter())
        .map(|(name, game)| (name, planets(game)))
        .collect()
}

/// Opens the stage in space with a profile of each game that this machine has.
pub fn stages() -> Checks {
    let games = [
        ("the stage in space with KOTOR", Game::Kotor1),
        ("the stage in space with KOTOR 2", Game::Kotor2),
    ];
    let mut checks: Checks = (games.into_iter())
        .map(|(name, game)| (name, stage_in_space(game)))
        .collect();
    checks.push(("a soldier called on the stage in space is drawn", called()));
    checks.push(("the list of a mod in the seat of a ship", scanner_list()));
    checks
}

/// The layout of the sample mod `customs`, and a manifest for it without the WASM modules of the
/// sample. They are there only after `kjk mod build`, and the check needs nothing of them.
const LIST_LAYOUT: &str = include_str!("../../../samples/mods/customs/ui/vehicle_hud.toml");
const LIST_MOD: &str = r#"
[mod]
id = "customs"
name = "The list of the sample"
version = "0.1.0"
schema_version = 1
redistributable = true
game = "tsl"
tier = 1
engine_api = "0.2"
authors = ["kjk"]
description = "The list of ships of the sample mod customs, for a check."

[capabilities]
ui = true
"#;

/// The sample mod `customs` lists the ships around while the player sits in a ship. The main screen
/// of KOTOR is hidden there. The key that hides the interface hides the list too.
fn scanner_list() -> Result<String, String> {
    const TITLE: &str = "LBL_CUSTOMS_TITLE";
    let (discovery, game) = (kjk_game::discover(), Game::Kotor2);
    if discovery.get(game).is_none() {
        return Ok("the game is not installed: skipped".into());
    }
    let mods = std::env::temp_dir().join(format!("kjk-list-{}", std::process::id()));
    let own = mods.join("customs");
    let failed = |error: std::io::Error| error.to_string();
    std::fs::create_dir_all(own.join("ui")).map_err(failed)?;
    std::fs::write(own.join("mod.toml"), LIST_MOD).map_err(failed)?;
    std::fs::write(own.join("ui/vehicle_hud.toml"), LIST_LAYOUT).map_err(failed)?;
    let text = format!(
        "name = \"list\"\ngame = \"{}\"\n[[layers]]\nname = \"game\"\nkind = \"install\"\n[[layers]]\nname = \"customs\"\nkind = \"mod_folder\"\npath = \"customs\"",
        game.key()
    );
    let profile = Profile::from_toml(&text)?;
    let profile = LoadedProfile::from_profile(profile, Some(&mods))?;
    let vm = ViewModel {
        hud: Some(HudView::default()),
        ..ViewModel::default()
    };
    let assets = GuiAssets::open(&discovery, game)?;
    let mut ui = Ui::new(Stack::new(ui::screens::open), Some(assets), vm, true);
    kjk_game::screens::set_campaign_with_profile(&mut ui, game, Some(&profile));
    let assets = ui.assets.as_mut().ok_or("no screens")?;
    if !assets.has_active_profile() {
        return Err("the screens do not open with the mod".into());
    }
    let mut over = OverPlay::default();
    let mut drawn = |seated: bool, hidden: bool| {
        let vehicle = VehicleValues {
            name: "Courier",
            seat: "pilot",
            ..VehicleValues::default()
        };
        ui.vm.bus.populate_vehicle(seated.then_some(&vehicle));
        (ui.vm.bus).set_mod("customs", "is_on", BusValue::Bool(seated));
        (ui.vm.bus).set_mod("customs", "title", BusValue::Text("Scanner".into()));
        let brush = ui::paint::Brush::new(assets.tokens().tsl, 1.0, true);
        let mut frame = Frame {
            assets: &mut *assets,
            vm: &ui.vm,
            brush,
            scale_factor: 1.0,
            settings: 0,
        };
        let state = PlayState {
            seated,
            hidden,
            ..PlayState::default()
        };
        let composed = over.compose(&mut frame, (800.0, 600.0), state, Vec::new());
        let has = |layer: &Shown| layer.list.marks.iter().any(|own| own.tag == TITLE);
        (composed.hud_shown, composed.layers.iter().any(has))
    };
    let (seat, hidden, foot) = (drawn(true, false), drawn(true, true), drawn(false, false));
    std::fs::remove_dir_all(&mods).map_err(failed)?;
    check(
        seat == (false, true) && hidden == (false, false) && foot == (true, false),
        format!(
            "in a seat the main screen shows {} and the list {}. With the interface hidden they show {} and {}, and on foot {} and {}",
            seat.0, seat.1, hidden.0, hidden.1, foot.0, foot.1
        ),
    )
}

/// The console can call an enemy on the pad, in open space and in the room of a ship. None of these
/// places is an area of the game with files of its own.
fn called() -> Result<String, String> {
    const SOLDIER: &str = "g_sithtroop01";
    let (discovery, game) = (kjk_game::discover(), Game::Kotor1);
    if discovery.get(game).is_none() {
        return Ok("the game is not installed: skipped".into());
    }
    let installer = crate::scenes::installer(&discovery, game.key())?;
    let modes = crate::builtin_combat_modes();
    let assets = SessionAssets::new(&discovery, None, false)?;
    let stage = assets.stage(&discovery, space_arena::NAME, None, (1, 1), &modes)?;
    let models = made::models_of(&installer, &stage.level, SOLDIER);
    check(
        models.as_ref().is_ok_and(|models| *models > 0),
        format!("the models of a soldier there: {models:?}"),
    )
}

fn stage_in_space(game: Game) -> Result<String, String> {
    let discovery = kjk_game::discover();
    if discovery.get(game).is_none() {
        return Ok("the game is not installed: skipped".into());
    }
    let text = format!(
        "name = \"stage\"\ngame = \"{}\"\n[[layers]]\nname = \"game\"\nkind = \"install\"",
        game.key()
    );
    let profile = LoadedProfile::from_profile(Profile::from_toml(&text)?, None)?;
    let assets = SessionAssets::new(&discovery, Some(&Arc::new(profile)), false)?;
    let modes = crate::builtin_combat_modes();
    let stage = assets.stage(&discovery, space_arena::NAME, None, (1, 1), &modes)?;
    let own = stage.installer.as_ref().map(|own| own.install().game);
    let ships = stage.level.crafts().len();
    check(
        own == Some(game) && ships > 0,
        format!("{ships} ships, and the files of {own:?}"),
    )
}

/// The ship for which the landing places are made.
const SHIP: &str = "kjk.vehicles:vehicle/courier";

/// How uneven the ground under a ship can be, in metres.
const UNEVEN_M: f32 = 0.8;

/// Loads every area with a landing place, from the games that this machine has.
pub fn landings() -> Checks {
    let games = [
        ("the landing places of KOTOR", Game::Kotor1),
        ("the landing places of KOTOR 2", Game::Kotor2),
    ];
    (games.into_iter())
        .map(|(name, game)| (name, room_to_land(game)))
        .collect()
}

fn room_to_land(game: Game) -> Result<String, String> {
    let Some((sites, found)) = in_landing_areas(game, uneven_places)? else {
        return Ok("the game is not installed: skipped".into());
    };
    let wrong: Vec<String> = found.into_iter().flatten().collect();
    let places: usize = sites.iter().map(|site| site.landings.len()).sum();
    check(
        wrong.is_empty() && places > 0,
        match wrong.is_empty() {
            true => format!(
                "the courier fits and stands on all {places} places in {} areas",
                sites.len()
            ),
            false => wrong.join("; "),
        },
    )
}

/// Loads each area of `game` that has a landing place, and asks `look` about it. The answers are
/// in the order of the sites. There is no answer when the game is not installed.
fn in_landing_areas(
    game: Game,
    look: impl Fn(&Level, &SiteRecord) -> Result<Vec<String>, String> + Sync,
) -> Result<Option<LandingAreas>, String> {
    let discovery = kjk_game::discover();
    let Ok(install) = kjk_game::installs::open(&discovery, game) else {
        return Ok(None);
    };
    let installer = crate::scenes::installer(&discovery, game.key())?;
    let universe = install.universe();
    let sites: Vec<SiteRecord> = (universe.sites())
        .filter(|site| !site.record.landings.is_empty())
        .map(|site| site.record.clone())
        .collect();
    // Each area takes some seconds to load, and the areas have nothing to do with each other.
    let next = std::sync::atomic::AtomicUsize::new(0);
    let work = || {
        let mut found = Vec::new();
        loop {
            let nth = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let Some(site) = sites.get(nth) else {
                return found;
            };
            let request = installer.request(&site.module, None, 1);
            let answer = (installer.plan_without_encounters(&request))
                .map_err(|why| format!("{}: {why}", site.module))
                .and_then(|plan| look(&plan.level, site));
            found.push((nth, answer.unwrap_or_else(|why| vec![why])));
        }
    };
    let mut found: Vec<(usize, Vec<String>)> = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..3).map(|_| scope.spawn(work)).collect();
        (workers.into_iter())
            .flat_map(|worker| {
                (worker.join())
                    .unwrap_or_else(|_| vec![(usize::MAX, vec!["a worker stopped".into()])])
            })
            .collect()
    });
    found.sort();
    let found = found.into_iter().map(|(_, answer)| answer).collect();
    Ok(Some((sites, found)))
}

/// The sites with a landing place, and what was found out about each of them.
type LandingAreas = (Vec<SiteRecord>, Vec<Vec<String>>);

/// Whether the courier fits on a landing place.
fn fits(room: &LandingRoom) -> bool {
    room.ground_m.is_some_and(|off| off.abs() < UNEVEN_M)
        && room.raised_m <= UNEVEN_M
        && room.blocked == 0
}

/// Whether the courier stands on the place `landing`, where it has the room `room`. The ramp of a
/// ship that floats stays up, and nobody can get out.
fn stands(level: &Level, room: &LandingRoom, landing: &LandingRecord) -> Result<bool, String> {
    vehicle_probes::ramps::stands(level, SHIP, (room.middle, landing.facing_deg))
}

/// What is wrong with the landing places of a site.
fn uneven_places(level: &Level, site: &SiteRecord) -> Result<Vec<String>, String> {
    let ship = sim::InternId::of(SHIP);
    let mut wrong = Vec::new();
    for (nth, landing) in site.landings.iter().enumerate() {
        let room = sim::landing_room(level, ship, landing).ok_or("there is no courier")?;
        if !fits(&room) {
            wrong.push(format!("{} place {nth}: {room:?}", site.module));
        }
        if !stands(level, &room, landing)? {
            wrong.push(format!(
                "{} place {nth}: the courier does not stand on the ground, {room:?}",
                site.module
            ));
        }
    }
    Ok(wrong)
}

/// Loads the areas inside of the ships, from the games that this machine has.
pub fn insides() -> Checks {
    let games = [
        ("the ships of KOTOR", Game::Kotor1),
        ("the ships of KOTOR 2", Game::Kotor2),
    ];
    (games.into_iter())
        .map(|(name, game)| (name, room_in_ships(game)))
        .collect()
}

/// A place in an area where a character has to have room.
struct Spot {
    module: String,
    what: String,
    /// The place of the soles, in metres.
    at: [f32; 3],
    frame: Seen,
}

/// How a record names a place in an area.
#[derive(Clone, Copy)]
enum Seen {
    /// From the ship. These are its middle in the area, and the points one metre ahead of it, to
    /// its left and above it.
    Ship([[f64; 3]; 4]),
    /// As a door of the area. People come in in this direction, in degrees.
    Door(f32),
}

impl Seen {
    fn facing_deg(self) -> Option<f32> {
        match self {
            Seen::Ship(_) => None,
            Seen::Door(facing) => Some(facing),
        }
    }
}

/// How far the floor can be above or below such a place, in metres.
const OFF_FLOOR_M: f32 = 0.25;

/// The places in the areas inside of the ships of a game, and the tags that the areas need.
struct ShipAreas {
    ships: usize,
    spots: Vec<Spot>,
    /// Each with the module of its area.
    tags: Vec<(String, String)>,
}

impl ShipAreas {
    fn of(vehicles: &vehicle_api::VehicleCatalog) -> ShipAreas {
        let mut all = ShipAreas {
            ships: 0,
            spots: Vec::new(),
            tags: Vec::new(),
        };
        for ship in vehicles.vehicles() {
            let Some(area) = ship.inside_area() else {
                continue;
            };
            all.ships += 1;
            let there = ship.seen_inside();
            let axes = [[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
            let from_ship = Seen::Ship(axes.map(|point| there.point(point)));
            let mut add = |module: &str, what: String, at: [f64; 3], frame: Seen| {
                all.spots.push(Spot {
                    module: module.to_ascii_lowercase(),
                    what: format!("{} {what}", ship.name),
                    at: at.map(|metres| metres as f32),
                    frame,
                });
            };
            for (nth, seat) in ship.seats.iter().enumerate() {
                for exit in &seat.record.exits {
                    let what = format!("exit of seat {nth}");
                    add(&area.module, what, there.point(*exit), from_ship);
                }
            }
            for hardpoint in &ship.hardpoints {
                let record = &hardpoint.record;
                for place in [record.repair_at, record.enter_at].into_iter().flatten() {
                    let at = there.point(place);
                    add(&area.module, hardpoint.name.clone(), at, from_ship);
                }
            }
            for (name, door) in &area.doors {
                let module = door.module.as_ref().unwrap_or(&area.module);
                if let Some(tag) = &door.tag {
                    (all.tags).push((module.to_ascii_lowercase(), tag.clone()));
                }
                let Some(place) = door.place() else { continue };
                let at = place.point([0.0; 3]);
                add(module, name.clone(), at, Seen::Door(door.facing_deg));
            }
        }
        all
    }

    fn modules(&self) -> std::collections::BTreeSet<&str> {
        (self.spots.iter().map(|spot| &*spot.module))
            .chain(self.tags.iter().map(|(module, _)| &**module))
            .collect()
    }
}

/// How far out of its area the door of a ship needs room, in metres. The door looks out of the
/// area, and the way back begins behind it.
const DOOR_ROOM_M: [f32; 3] = [-1.0, 0.0, 0.6];

/// The points that need room for a character when a spot is at `at`. The way out of a door leads
/// against the direction in which people come in, which is `facing_deg`.
fn points(at: [f32; 3], facing_deg: Option<f32>) -> Vec<[f32; 3]> {
    let Some(facing) = facing_deg else {
        return vec![at];
    };
    let (sin, cos) = facing.to_radians().sin_cos();
    (DOOR_ROOM_M.iter())
        .map(|out| [at[0] - cos * out, at[1] - sin * out, at[2]])
        .collect()
}

/// The points of a spot at `at` where a character has no room, each with what is there.
fn no_room(
    level: &Level,
    at: [f32; 3],
    facing_deg: Option<f32>,
) -> Vec<([f32; 3], Option<[f32; 3]>)> {
    (points(at, facing_deg).into_iter())
        .map(|point| (point, sim::standing_room(level, point)))
        .filter(|(point, stands)| !stands.is_some_and(|at| (at[2] - point[2]).abs() < OFF_FLOOR_M))
        .collect()
}

/// Every place in the areas of the ships has room for a character: the exits of the seats, the
/// repair spots, the places for the escape pods, and the doors with the way back behind them.
fn room_in_ships(game: Game) -> Result<String, String> {
    let discovery = kjk_game::discover();
    let Ok(install) = kjk_game::installs::open(&discovery, game) else {
        return Ok("the game is not installed: skipped".into());
    };
    let installer = crate::scenes::installer(&discovery, game.key())?;
    let areas = ShipAreas::of(&install.vehicles());
    let modules = areas.modules();
    let mut wrong = Vec::new();
    for module in &modules {
        let request = installer.request(module, None, 1);
        let plan = installer.plan_without_encounters(&request);
        let level = plan.map_err(|why| format!("{module}: {why}"))?.level;
        for spot in areas.spots.iter().filter(|spot| spot.module == **module) {
            for (point, stands) in no_room(&level, spot.at, spot.frame.facing_deg()) {
                wrong.push(format!("{module} {} {point:.2?}: {stands:.2?}", spot.what));
            }
        }
        for (_, tag) in areas.tags.iter().filter(|(own, _)| own == module) {
            let known = level
                .module()
                .is_some_and(|own| own.entry_for(Some(tag)).1.is_some());
            if !known {
                wrong.push(format!("{module} has no {tag}"));
            }
        }
    }
    check(
        wrong.is_empty() && areas.ships > 0,
        match wrong.is_empty() {
            true => format!(
                "a character has room in all {} places of {} ships in {} areas",
                areas.spots.len(),
                areas.ships,
                modules.len()
            ),
            false => wrong.join("; "),
        },
    )
}

/// Loads the areas behind the ports of the stations, from the games that this machine has.
pub fn ports() -> Checks {
    let games = [
        ("the ports of KOTOR", Game::Kotor1),
        ("the ports of KOTOR 2", Game::Kotor2),
    ];
    (games.into_iter())
        .map(|(name, game)| (name, behind_ports(game)))
        .collect()
}

/// Where a character needs room at a port of a station, in metres behind the opening. The last place
/// is in the airlock. Nobody comes further into it than that, because the game puts them into the
/// ship before.
const PORT_ROOM_M: [f32; 4] = [-2.5, -1.5, 0.0, 0.4];

/// How far a shot has to fly behind the opening without hitting anything, in metres. A sonic blaster
/// has the fastest shots. They fly 0.71 m in one step of the simulation, and the game looks at the
/// opening once in each step.
const SHOT_ROOM_M: f32 = 0.9;

/// Where shots fly through the opening: so far to the side and so high above the floor, in metres.
const SHOTS_M: [[f32; 2]; 5] = [[0.0, 1.2], [-0.7, 0.3], [0.7, 0.3], [-0.7, 2.3], [0.7, 2.3]];

/// Every port leads to a place that its area has in a world with flights. A character walks from the
/// room into the opening there, and a shot flies through the opening. The hatch of the airlock is
/// behind it.
fn behind_ports(game: Game) -> Result<String, String> {
    let discovery = kjk_game::discover();
    let Ok(install) = kjk_game::installs::open(&discovery, game) else {
        return Ok("the game is not installed: skipped".into());
    };
    let installer = crate::scenes::installer(&discovery, game.key())?.in_space();
    let universe = install.universe();
    let (mut wrong, mut right) = (Vec::new(), Vec::new());
    for port in universe.ports() {
        let site =
            (port.record.site.as_deref()).and_then(|site| universe.site(sim::InternId::of(site)));
        let Some((site, place)) = site.zip(port.record.way_in().place()) else {
            wrong.push(format!("{} has no place in an area", port.name));
            continue;
        };
        let request = installer.request(&site.area, None, 1);
        let plan = installer.plan_without_encounters(&request);
        let level = plan.map_err(|why| format!("{}: {why}", site.area))?.level;
        let at = |[out, side, up]: [f32; 3]| place.point([out, side, up]).map(|part| part as f32);
        let floors = PORT_ROOM_M.map(|out| {
            let asked = at([out, 0.0, 0.0]);
            (asked, sim::standing_room(&level, asked))
        });
        let mut faults = Vec::new();
        for (asked, stands) in floors {
            if !stands.is_some_and(|found| (found[2] - asked[2]).abs() < OFF_FLOOR_M) {
                faults.push(format!("no room at {asked:.2?}: {stands:.2?}"));
            }
        }
        let ends =
            [&floors[0], &floors[floors.len() - 1]].map(|(asked, stands)| stands.unwrap_or(*asked));
        if !sim::way_between(&level, ends[0], ends[1]) {
            faults.push(format!("no way from {:.2?} to {:.2?}", ends[0], ends[1]));
        }
        let flies = |[side, up]: [f32; 2], to: f32| {
            let ends = [-1.0, to].map(|out| at([out, side, up]));
            let hit = (level.collision()).trace(ends[0], ends[1], &Extents::POINT, Contents::SOLID);
            hit.fraction >= 1.0
        };
        for shot in SHOTS_M {
            if !flies(shot, SHOT_ROOM_M) {
                faults.push(format!("a shot at {shot:?} hits something in the airlock"));
            }
            if flies(shot, 2.0 * SHOT_ROOM_M) {
                faults.push(format!("no hatch behind the opening at {shot:?}"));
            }
        }
        match faults.is_empty() {
            true => right.push(format!("{} in {}", port.name, site.area)),
            false => wrong.extend(faults.iter().map(|fault| format!("{}: {fault}", site.area))),
        }
    }
    check(
        wrong.is_empty() && !right.is_empty(),
        match wrong.is_empty() {
            true => format!(
                "people and shots go through the airlocks of {}",
                right.join(", ")
            ),
            false => wrong.join("; "),
        },
    )
}

/// Looks for other places where the two checks above say that a place of a record is wrong. It is
/// a tool for whoever writes the records: it prints the closest places that are free, and it never
/// fails because a record is wrong.
pub fn searches() -> Checks {
    let landings = [
        ("free landing places of KOTOR", Game::Kotor1),
        ("free landing places of KOTOR 2", Game::Kotor2),
    ];
    let ships = [
        ("free places in the ships of KOTOR", Game::Kotor1),
        ("free places in the ships of KOTOR 2", Game::Kotor2),
    ];
    (landings.into_iter())
        .map(|(name, game)| (name, other_landings(game)))
        .chain((ships.into_iter()).map(|(name, game)| (name, other_spots(game))))
        .collect()
}

/// How many places a search prints for each wrong one.
const MOST_FOUND: usize = 5;
/// How far a search for a landing place goes, and how far apart the places are that it tries, in
/// metres.
const LANDING_REACH_M: f32 = 90.0;
const LANDING_STEP_M: f32 = 2.0;
/// The same for a place inside of a ship.
const SPOT_REACH_M: f32 = 12.0;
const SPOT_STEP_M: f32 = 0.2;

/// The points around the origin up to `reach`, the closest first.
fn around(reach: f32, step: f32) -> Vec<[f32; 2]> {
    let most = (reach / step) as i32;
    let mut all: Vec<[i32; 2]> = (-most..=most)
        .flat_map(|x| (-most..=most).map(move |y| [x, y]))
        .filter(|[x, y]| x * x + y * y <= most * most)
        .collect();
    all.sort_by_key(|[x, y]| (x * x + y * y, *x, *y));
    (all.into_iter())
        .map(|at| at.map(|steps| steps as f32 * step))
        .collect()
}

fn way_m(from: [f32; 3], to: [f32; 3]) -> f32 {
    (from[0] - to[0]).hypot(from[1] - to[1])
}

fn other_landings(game: Game) -> Result<String, String> {
    let Some((_, found)) = in_landing_areas(game, closest_landings)? else {
        return Ok("the game is not installed: skipped".into());
    };
    let lines: Vec<String> = found.into_iter().flatten().collect();
    Ok(match lines.is_empty() {
        true => "the courier fits and stands on every place of the records".into(),
        false => format!("\n{}", lines.join("\n")),
    })
}

/// For each landing place of `site` on which the courier does not fit or stand the closest places
/// where it does. A place is left out where the courier would touch one that lands on another
/// place of the site.
fn closest_landings(level: &Level, site: &SiteRecord) -> Result<Vec<String>, String> {
    let ship = sim::InternId::of(SHIP);
    let courier = level
        .vehicles()
        .vehicle(ship)
        .ok_or("there is no courier")?;
    let (low, high) = courier.bounds;
    let across = (high[0] - low[0]).hypot(high[1] - low[1]);
    let room = |landing: &LandingRecord| sim::landing_room(level, ship, landing);
    let entry = level
        .module()
        .map(|module| module.entry_for(None).0.position);
    let mut lines = Vec::new();
    for (nth, landing) in site.landings.iter().enumerate() {
        let now = room(landing).ok_or("there is no courier")?;
        if fits(&now) && stands(level, &now, landing)? {
            continue;
        }
        lines.push(format!(
            "{} place {nth} at {:.2?} facing {}: {now:.2?}",
            site.module, landing.at, landing.facing_deg
        ));
        let mut found: Vec<LandingRecord> = Vec::new();
        for [x, y] in around(LANDING_REACH_M, LANDING_STEP_M) {
            if found.len() == MOST_FOUND {
                break;
            }
            let at = [landing.at[0] + x, landing.at[1] + y];
            let others = (site.landings.iter().enumerate()).filter(|(other, _)| *other != nth);
            let is_taken = others
                .map(|(_, other)| other.at)
                .any(|other| way_m(other, [at[0], at[1], 0.0]) < across)
                || (found.iter()).any(|has| way_m(has.at, [at[0], at[1], 0.0]) < 4.0);
            if is_taken {
                continue;
            }
            // The ground can be much higher or lower than at the place of the record.
            let free = [0.0, 7.0, -7.0].into_iter().find_map(|up| {
                let probe = LandingRecord {
                    at: [at[0], at[1], landing.at[2] + up],
                    ..landing.clone()
                };
                let ground = probe.at[2] + room(&probe)?.ground_m?;
                (0..24).find_map(|turn| {
                    // The closest angles to the one of the record come first.
                    let turned = (turn + 1) / 2 * if turn % 2 == 0 { 15 } else { -15 };
                    let there = LandingRecord {
                        at: [at[0], at[1], (ground * 100.0).round() / 100.0],
                        facing_deg: (landing.facing_deg + turned as f32).rem_euclid(360.0),
                    };
                    fits(&room(&there)?).then_some(there)
                })
            });
            let Some(there) = free else { continue };
            let room = room(&there).ok_or("there is no courier")?;
            if !stands(level, &room, &there)? {
                continue;
            }
            // Who gets out needs room beside the ship, and a way into the area.
            let beside = (0..8).filter_map(|side| {
                let (sin, cos) = (side as f32 * 45.0).to_radians().sin_cos();
                let away = across * 0.5 + 1.0;
                let at = [
                    there.at[0] + cos * away,
                    there.at[1] + sin * away,
                    there.at[2],
                ];
                sim::standing_room(level, at)
            });
            let beside: Vec<[f32; 3]> = beside.collect();
            let leads = entry.is_some_and(|entry| {
                (beside.iter()).any(|from| sim::way_between(level, *from, entry))
            });
            lines.push(format!(
                "    {{ at = {:?}, facing_deg = {} }}: {:.1} m away, ground {:.2}, raised {:.2}, \
                 blocked {}, room for people on {} of 8 sides, {}",
                there.at,
                there.facing_deg,
                way_m(there.at, landing.at),
                room.ground_m.unwrap_or(f32::NAN),
                room.raised_m,
                room.blocked,
                beside.len(),
                match leads {
                    true => "a way to the entry of the area",
                    false => "no way to the entry of the area",
                }
            ));
            found.push(there);
        }
        if found.is_empty() {
            lines.push(format!("    nothing is free within {LANDING_REACH_M} m"));
        }
    }
    Ok(lines)
}

/// The places in the ships of a game, each with the level of its area.
fn ship_spots(game: Game) -> Result<Option<Vec<(Spot, Level)>>, String> {
    let discovery = kjk_game::discover();
    let Ok(install) = kjk_game::installs::open(&discovery, game) else {
        return Ok(None);
    };
    let installer = crate::scenes::installer(&discovery, game.key())?;
    let areas = ShipAreas::of(&install.vehicles());
    let mut levels = std::collections::BTreeMap::new();
    for module in areas.modules() {
        let request = installer.request(module, None, 1);
        let plan = installer.plan_without_encounters(&request);
        let level = plan.map_err(|why| format!("{module}: {why}"))?.level;
        levels.insert(module.to_string(), level);
    }
    let with_level = |spot: Spot| {
        let level = levels[&spot.module].clone();
        (spot, level)
    };
    Ok(Some(areas.spots.into_iter().map(with_level).collect()))
}

/// A ship of both games has one record, so its places have to be free in the areas of both.
fn other_spots(game: Game) -> Result<String, String> {
    let Some(spots) = ship_spots(game)? else {
        return Ok("the game is not installed: skipped".into());
    };
    let other = match game {
        Game::Kotor1 => Game::Kotor2,
        _ => Game::Kotor1,
    };
    let others = ship_spots(other)?.unwrap_or_else(Vec::new);
    let mut lines = Vec::new();
    for (spot, level) in &spots {
        if !no_room(level, spot.at, spot.frame.facing_deg()).is_empty() {
            let same = others.iter().find(|(other, _)| other.what == spot.what);
            closest_spots(level, spot, same, &mut lines);
        }
    }
    Ok(match lines.is_empty() {
        true => "a character has room in every place of the records".into(),
        false => format!("\n{}", lines.join("\n")),
    })
}

/// Adds the closest places with room for a character to `lines`. A door can also look into another
/// direction there. `other` is the same place of the ship in the other game, where it has to be
/// free too.
fn closest_spots(
    level: &Level,
    spot: &Spot,
    other: Option<&(Spot, Level)>,
    lines: &mut Vec<String>,
) {
    let is_free_there = |at: [f32; 3]| match (spot.frame, other) {
        (Seen::Ship(ship), Some((Spot { frame, .. }, level))) => match frame {
            Seen::Ship(there) => {
                no_room(level, area_point(*there, ship_point(ship, at)), None).is_empty()
            }
            Seen::Door(_) => true,
        },
        _ => true,
    };
    lines.push(format!("{} {} at {:.2?}", spot.module, spot.what, spot.at));
    let entry = level
        .module()
        .map(|module| module.entry_for(None).0.position);
    let turns: &[f32] = match spot.frame {
        Seen::Door(_) => &[0.0, 90.0, -90.0, 180.0, 45.0, -45.0, 135.0, -135.0],
        Seen::Ship(_) => &[0.0],
    };
    let mut found: Vec<[f32; 3]> = Vec::new();
    for [x, y] in around(SPOT_REACH_M, SPOT_STEP_M) {
        if found.len() == MOST_FOUND {
            break;
        }
        let at = [spot.at[0] + x, spot.at[1] + y];
        if (found.iter()).any(|has| way_m(*has, [at[0], at[1], 0.0]) < 0.8) {
            continue;
        }
        let free = [0.0, 0.8, -0.8, 1.6, -1.6].into_iter().find_map(|up| {
            let floor = sim::standing_room(level, [at[0], at[1], spot.at[2] + up])?[2];
            let there = [at[0], at[1], (floor * 100.0).round() / 100.0];
            (turns.iter())
                .map(|turn| (spot.frame.facing_deg()).map(|facing| facing + turn))
                .find(|facing| no_room(level, there, *facing).is_empty() && is_free_there(there))
                .map(|facing| (there, facing))
        });
        let Some((there, facing)) = free else {
            continue;
        };
        let record = match (spot.frame, facing) {
            (Seen::Ship(ship), _) => format!("in the ship {:.2?}", ship_point(ship, there)),
            (_, facing) => format!("facing_deg = {:?}", facing.unwrap_or(0.0)),
        };
        let leads = entry.is_some_and(|entry| sim::way_between(level, there, entry));
        lines.push(format!(
            "    in the area {there:.2?}, {record}: {:.1} m away, {}",
            way_m(there, spot.at),
            match leads {
                true => "a way to the entry of the area",
                false => "no way to the entry of the area",
            }
        ));
        found.push(there);
    }
    if found.is_empty() {
        lines.push(format!("    nothing is free within {SPOT_REACH_M} m"));
    }
}

/// The point `at` of the area, in metres from the middle of the ship and along its axes.
fn ship_point([middle, ahead, left, above]: [[f64; 3]; 4], at: [f32; 3]) -> [f64; 3] {
    [ahead, left, above].map(|point| {
        (0..3)
            .map(|axis| (point[axis] - middle[axis]) * (f64::from(at[axis]) - middle[axis]))
            .sum()
    })
}

/// The way back: the point of the area for the point `at` of the ship.
fn area_point([middle, ahead, left, above]: [[f64; 3]; 4], at: [f64; 3]) -> [f32; 3] {
    std::array::from_fn(|axis| {
        let ways = [ahead, left, above].map(|point| point[axis] - middle[axis]);
        let way: f64 = ways.iter().zip(at).map(|(way, far)| way * far).sum();
        (middle[axis] + way) as f32
    })
}

fn planets(game: Game) -> Result<String, String> {
    let Ok(install) = kjk_game::installs::open(&kjk_game::discover(), game) else {
        return Ok("the game is not installed: skipped".into());
    };
    let universe = install.universe();
    let base = install.resolver(None)?;
    let table = base.two_da("planetary").ok_or("no planetary.2da")?;
    let mut wrong = Vec::new();
    let mut rows = 0;
    for row in 0..table.cells.len() {
        let label = table
            .text(row, "label")
            .unwrap_or_else(String::new)
            .to_lowercase();
        let Some(name) = table
            .int(row, "name")
            .and_then(|name| u32::try_from(name).ok())
        else {
            continue;
        };
        if NO_PLACE.contains(&label.as_str()) || label.starts_with("live_planet") && row > 11 {
            continue;
        }
        rows += 1;
        if let Err(why) = same(&universe, &table, row, name) {
            wrong.push(format!("{label}: {why}"));
        }
    }
    let mut areas = 0;
    for site in universe.sites() {
        areas += 1;
        let module = &site.record.module;
        let own = &site.record.name;
        match area_name(&install.resolver(Some(module))?) {
            Ok(name) if *own == ShownText::Line(name) => {}
            other => wrong.push(format!(
                "{module}: named {own:?}, and the game says {other:?}"
            )),
        }
    }
    check(
        wrong.is_empty() && rows > 0 && areas > 0,
        match wrong.is_empty() {
            true => format!("{rows} planets and stations and {areas} areas are as in the game"),
            false => wrong.join("; "),
        },
    )
}

/// Whether a body or a station has the name `name`, and the model and the picture of
/// `row`.
fn same(universe: &UniverseCatalog, table: &TwoDa, row: usize, name: u32) -> Result<(), String> {
    let line = ShownText::Line(name);
    let place = (universe.systems())
        .flat_map(|system| &system.places)
        .find(|place| universe.shown_name(**place) == Some(&line))
        .ok_or(format!("no record has the name {name}"))?;
    let rows = (universe.body(*place).map(|body| &body.record.map_rows)).or_else(|| {
        universe
            .station(*place)
            .map(|station| &station.record.map_rows)
    });
    if !rows.is_some_and(|rows| rows.iter().any(|own| usize::from(*own) == row)) {
        return Err(format!("the record does not have the row {row}"));
    }
    // A station has no look.
    let Some(body) = universe.body(*place) else {
        return Ok(());
    };
    let look = (universe.look(body.record.look.as_deref())).ok_or("the planet has no look")?;
    let cell = |column: &str| {
        (table.text(row, column))
            .filter(|cell| !cell.is_empty())
            .map(|cell| cell.to_lowercase())
    };
    let own = (look.record.model.clone(), look.record.icon.clone());
    let games = (cell("model"), cell("icon"));
    if own != games {
        return Err(format!("the record has {own:?} and the game {games:?}"));
    }
    Ok(())
}

/// The number of the line that names the area of a module.
fn area_name(module: &vfs::resolver::Resolver) -> Result<u32, String> {
    let gff = |name: &str, kind: ResType| {
        let bytes = module.read(name, kind).ok_or(format!("no {name}"))?;
        Gff::parse(&bytes).map_err(|error| error.to_string())
    };
    let area = (gff("module", ResType::IFO)?.root)
        .resref("Mod_Entry_Area")
        .ok_or("module.ifo names no area")?;
    match gff(&area, ResType::ARE)?.root.get("Name") {
        Some(GffValue::LocString(name)) => Ok(name.strref),
        other => Err(format!("the area's name is {other:?}")),
    }
}
