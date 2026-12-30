//! Checks of the star systems: the one that comes with kjk, those of a mod and
//! those that a generator makes up.

use std::collections::BTreeSet;
use std::sync::Arc;

use record::{ContentRecords, list_problems, parse_record_toml};
use serde_json::Value;
use sim::probe::star_map::{SiteTrip, galaxies_after_a_load, site_trip};
use sim::probe::{Checks, check};
use sim_core::InternId;
use sim_world::engine::EngineBuilder;
use space_api::{
    GeneratedGalaxies, GeneratedRecord, ShownText, SpaceEngine, SpacePlugins, SystemGenerator,
    UniverseCatalog, sector_of,
};
use space_builtin::FrontierV1;
use vehicle_api::VehicleCatalog;

use crate::vehicles;

const HALVANE: &str = "kjk.space:system/halvane";
const SUN: &str = "kjk.space:body/halvane_sun";
const PRIME: &str = "kjk.space:body/halvane_prime";
const MOON: &str = "kjk.space:body/orsk";
const STATION: &str = "kjk.space:station/halvane_waystation";
const FRONTIER: &str = "kjk.space:frontier";
const FAR: &str = "probe:galaxy/far";

const DAY_MS: u64 = 86_400_000;
const MM_PER_KM: i64 = 1_000_000;

/// Which seed and which sectors the checks of the generator use.
const SEED: u32 = 77;
const SECTORS: [[i32; 3]; 5] = [[0, 0, 0], [1, 0, 0], [-1, 0, 0], [0, -4, 1], [12, 7, -3]];

/// The hash of what the first version of the generator writes for [`SECTORS`]. It
/// never changes, because old saves depend on it.
const FIRST_VERSION: &str = "79f123a8dd1c404e6e959d4cf451c549aead97eeb891344e593b060311ce066d";

/// A mod that adds a planet with an area to the system of kjk, moves its station
/// and adds a system of its own with a lane to it.
const MOD: &str = r#"
schema = 1

[[records]]
record = "probe.stars:body/verge"
[records.fields]
name = "Verge"
kind = "planet"
parent = "kjk.space:body/halvane_sun"
radius_km = 5_000
space_radius_km = 50_000
orbit = { radius_km = 240_000_000, period_days = 700 }
sites = ["probe.stars:site/verge_landing"]

[[records]]
record = "probe.stars:site/verge_landing"
[records.fields]
name = "Verge landing"
kind = "map"
module = "verge_port"

[[records]]
record = "kjk.space:station/halvane_waystation"
[records.fields.orbit]
radius_km = 18_000

[[records]]
record = "probe.stars:system/lone"
[records.fields]
name = "Lone"
galaxy_km = [212_000_000_000_000_000, -83_900_000_000_000_000, 1_100_000_000_000_000]
stars = ["probe.stars:body/lone_sun"]

[[records]]
record = "probe.stars:body/lone_sun"
[records.fields]
name = "Lone"
kind = "star"
radius_km = 500_000

[[records]]
record = "probe.stars:lane/lone_halvane"
[records.fields]
from = "probe.stars:system/lone"
to = "kjk.space:station/halvane_waystation"
one_way = true
"#;

/// A mod with one planet that has three areas, which the galaxy map of KOTOR
/// offers in three ways: always, when a script has allowed it, and with a script
/// of its own.
const ON_MAP: &str = r#"
schema = 1

[[records]]
record = "probe.map:body/verge"
[records.fields]
name = "Verge"
kind = "planet"
parent = "kjk.space:body/halvane_sun"
radius_km = 5_000
orbit = { radius_km = 240_000_000, period_days = 700 }
sites = ["probe.map:site/harbour", "probe.map:site/ruin", "probe.map:site/camp"]

[[records]]
record = "probe.map:site/harbour"
[records.fields]
kind = "map"
module = "Verge_harb"
waypoint = "wp_landing"
galaxy_map = { at = [0.3, 0.6], description = "A quiet harbour.", movies = ["Hyper01"] }

[[records]]
record = "probe.map:site/ruin"
[records.fields]
name = "The old ruin"
module = "verge_ruin"
galaxy_map = { at = [0.5, 0.6], needs_global = "VERGE_RUIN_OPEN" }

[[records]]
record = "probe.map:site/camp"
[records.fields]
module = "verge_camp"
galaxy_map = { at = [0.7, 0.6], script = "probe_site" }
"#;

/// Records with one mistake each, and what the message has to say.
const WRONG: [(&str, &str, &str); 17] = [
    (
        "a map whose name is too long",
        r#"record = "p.x:site/a"
fields = { kind = "map", module = "a_long_map_name" }"#,
        "the name of a map has at most 12 letters",
    ),
    (
        "a place beside the galaxy map",
        r#"record = "p.x:site/a"
fields = { module = "danm13", galaxy_map = { at = [0.5, 1.5] } }"#,
        "field `galaxy_map.at`: the place on the map is two numbers from 0 to 1",
    ),
    (
        "a script whose name is too long",
        r#"record = "p.x:site/a"
fields = { module = "danm13", galaxy_map = { at = [0.5, 0.5], script = "a_script_with_a_long_name" } }"#,
        "is no name of a file of the game",
    ),
    (
        "a parent that does not exist",
        r#"record = "p.x:body/a"
fields = { name = "A", kind = "moon", parent = "p.x:body/none", radius_km = 10 }"#,
        "field `parent`: there is no body record `p.x:body/none`",
    ),
    (
        "a parent of another kind",
        r#"record = "p.x:body/a"
fields = { name = "A", kind = "moon", parent = "kjk.space:system/halvane", radius_km = 10 }"#,
        "is not the id of a body record",
    ),
    (
        "a planet without a parent",
        r#"record = "p.x:body/a"
fields = { name = "A", kind = "planet", radius_km = 10 }"#,
        "it needs a parent",
    ),
    (
        "a star that no system lists",
        r#"record = "p.x:body/a"
fields = { name = "A", kind = "star", radius_km = 10 }"#,
        "no system lists this star",
    ),
    (
        "a place that is too far away",
        r#"record = "p.x:body/a"
fields = { name = "A", kind = "planet", parent = "kjk.space:body/halvane_sun", radius_km = 10, orbit = { radius_km = 9_500_000_000 } }"#,
        "9,000,000,000",
    ),
    (
        "an orbit and a spot at once",
        r#"record = "p.x:poi/a"
fields = { name = "A", parent = "kjk.space:body/orsk", at_km = [5, 0, 0], orbit = { radius_km = 100 } }"#,
        "a place has an orbit or stands at one spot",
    ),
    (
        "a planet of a belt",
        r#"record = "p.x:body/a"
fields = { name = "A", kind = "planet", parent = "kjk.space:body/the_shoal", radius_km = 10 }"#,
        "nothing can go around a belt",
    ),
    (
        "a landing that kjk cannot do yet",
        r#"record = "p.x:site/a"
fields = { module = "danm13", transition = "seamless" }"#,
        "Use `loading` or `masked`",
    ),
    (
        "a way down that is shown for no time",
        r#"record = "p.x:site/a"
fields = { module = "danm13", transition = "masked" }"#,
        "a `masked` way needs the time",
    ),
    (
        "two places on one spot of the galaxy map",
        r#"record = "p.x:body/a"
fields = { name = "A", kind = "moon", parent = "kjk.space:body/orsk", radius_km = 10, map_rows = [7, 7] }"#,
        "has the row 7 of the galaxy map already",
    ),
    (
        "a station whose vehicle does not exist",
        r#"record = "p.x:station/a"
fields = { name = "A", parent = "kjk.space:body/orsk", vehicle = "p.x:vehicle/none" }"#,
        "there is no vehicle record `p.x:vehicle/none`",
    ),
    (
        "a port that is no dock port",
        r#"record = "p.x:port/a"
fields = { station = "kjk.space:station/halvane_waystation", hardpoint = "dock_left" }"#,
        "has no dock port of this name",
    ),
    (
        "a lane inside one system",
        r#"record = "p.x:lane/a"
fields = { from = "kjk.space:body/orsk", to = "kjk.space:body/cinder" }"#,
        "a lane joins two different systems",
    ),
    (
        "a field with a wrong name",
        r#"record = "p.x:body/a"
fields = { name = "A", kind = "planet", parent = "kjk.space:body/halvane_sun", radius = 10 }"#,
        "Did you mean `radius_km`?",
    ),
];

pub fn probes() -> Checks {
    vec![
        ("the star system of kjk", own_system()),
        ("the star systems of the games", games()),
        ("orbits", orbits()),
        ("what a ship moves along with", spaces()),
        ("a mod adds a planet and moves a station", modded()),
        ("wrong records of space are named", wrong()),
        ("a mod's planet is on the galaxy map", on_map()),
        ("a mod changes a planet of the galaxy map", changed_row()),
        ("a galaxy takes the place of all others", replaced()),
        ("a generated galaxy", generated()),
        ("the first generator writes the same", versions()),
        ("an old save keeps its own galaxy", old_save()),
    ]
}

/// The star systems of KOTOR beside those of kjk.
pub fn kotor() -> Result<UniverseCatalog, String> {
    let mut records = space_builtin::records()?;
    records.add(space_kotor::records(vfs::Game::Kotor1)?)?;
    catalog(&records)
}

fn catalog(records: &ContentRecords) -> Result<UniverseCatalog, String> {
    grown(records, &plugins()?, &GeneratedGalaxies::default())
}

/// The vehicles of kjk with those of `records`, such as the hulls of stations.
fn with_vehicles_of(records: &ContentRecords) -> Result<VehicleCatalog, String> {
    let mut all = vehicle_builtin::records()?;
    all.add(records.clone())?;
    crate::checked(&all)
}

/// The star systems of `records` with those that `plugins` make for a game that
/// keeps `kept`.
fn grown(
    records: &ContentRecords,
    plugins: &SpacePlugins,
    kept: &GeneratedGalaxies,
) -> Result<UniverseCatalog, String> {
    space_builtin::catalog(records, &with_vehicles_of(records)?, plugins, kept)
        .map_err(|problems| list_problems(&problems))
}

fn own() -> Result<UniverseCatalog, String> {
    catalog(&space_builtin::records()?)
}

fn id(name: &str) -> InternId {
    InternId::of(name)
}

fn away_mm(a: [i64; 3], b: [i64; 3]) -> f64 {
    let squared: f64 = (0..3)
        .map(|axis| (a[axis] - b[axis]) as f64)
        .map(|part| part * part)
        .sum();
    squared.sqrt()
}

fn own_system() -> Result<String, String> {
    let catalog = own()?;
    let system = catalog.system(id(HALVANE)).ok_or("there is no Halvane")?;
    let mut seen = Vec::new();
    for place in &system.places {
        let place = catalog.place(*place).ok_or("a place is missing")?;
        if place.system != system.id {
            return Err(format!("{} belongs to another system", place.name));
        }
        if !place.parent.is_none_or(|parent| seen.contains(&parent)) {
            return Err(format!("{} comes before its parent", place.name));
        }
        seen.push(place.id);
    }
    let station = catalog.station(id(STATION)).ok_or("there is no station")?;
    let vehicles = vehicles()?;
    let vehicle = (station.record.vehicle.as_deref())
        .and_then(|vehicle| vehicles.vehicle(id(vehicle)))
        .ok_or("the station has no vehicle")?;
    Ok(format!(
        "{} places around {}. The station is the vehicle `{}`",
        seen.len(),
        system.record.stars[0],
        vehicle.name
    ))
}

/// The planets of KOTOR and KOTOR 2 beside the star system of kjk, and a mod that adds
/// a moon to a planet that both games have.
fn games() -> Result<String, String> {
    let moon = r#"
schema = 1
record = "probe.moon:body/dantooine_moon"

[fields]
name = "Second moon"
kind = "moon"
parent = "kjk.space:body/dantooine"
radius_km = 900
orbit = { radius_km = 200_000, period_days = 20 }
"#;
    let mut says = Vec::new();
    for game in [vfs::Game::Kotor1, vfs::Game::Kotor2] {
        let mut records = space_builtin::records()?;
        records.add(space_kotor::records(game)?)?;
        let patches = parse_record_toml(moon, "moon.rec.toml")?;
        let catalog = catalog(&records.with(&[("probe.moon".into(), patches)])?)?;
        let moon = id("probe.moon:body/dantooine_moon");
        let system = catalog.place(moon).map(|place| place.system);
        if system != Some(id("kjk.space:system/dantooine")) {
            return Err(format!("the moon of the mod is in {system:?}"));
        }
        if catalog.on_galaxy_map().next().is_some() {
            return Err("a planet of the game would be on the galaxy map twice".into());
        }
        // Two planets at one place would hide each other on a map of the galaxy.
        let systems: Vec<_> = catalog.systems().collect();
        for (nth, one) in systems.iter().enumerate() {
            for other in &systems[nth + 1..] {
                let apart = catalog.light_years(one.id, other.id).unwrap_or(0.0);
                if apart < 100.0 {
                    return Err(format!(
                        "{} and {} are only {apart:.0} light years apart",
                        one.name, other.name
                    ));
                }
            }
        }
        says.push(format!(
            "{} has {} systems with {} areas",
            game.key(),
            systems.len(),
            catalog.sites().count()
        ));
    }
    Ok(says.join(", "))
}

/// A project has a galaxy of its own that takes the place of all others. It takes Dantooine over
/// from the game. A lane to a star system that is gone is named.
fn replaced() -> Result<String, String> {
    let own = r#"
schema = 1

[[records]]
record = "probe.own:galaxy/home"
[records.fields]
name = "Home"
replaces_others = true

[[records]]
record = "probe.own:system/hearth"
[records.fields]
name = "Hearth"
galaxy = "probe.own:galaxy/home"
galaxy_km = [0, 0, 0]
stars = ["probe.own:body/hearth_sun"]

[[records]]
record = "probe.own:body/hearth_sun"
[records.fields]
name = "Hearth's Sun"
kind = "star"
radius_km = 600_000

[[records]]
record = "kjk.space:system/dantooine"
[records.fields]
galaxy = "probe.own:galaxy/home"
"#;
    let lane = r#"
[[records]]
record = "probe.own:lane/lost"
[records.fields]
from = "probe.own:system/hearth"
to = "kjk.space:system/halvane"
"#;
    let mut says = Vec::new();
    for game in [vfs::Game::Kotor1, vfs::Game::Kotor2] {
        let mut records = space_builtin::records()?;
        records.add(space_kotor::records(game)?)?;
        let with = |text: &str| -> Result<UniverseCatalog, String> {
            let patches = parse_record_toml(text, "own.rec.toml")?;
            catalog(&(records.clone()).with(&[("probe.own".into(), patches)])?)
        };
        let before = with(&own.replace("replaces_others = true", ""))?;
        let after = with(own)?;
        let names: BTreeSet<&str> = after.systems().map(|one| one.name.as_str()).collect();
        let wanted = ["kjk.space:system/dantooine", "probe.own:system/hearth"];
        if names != BTreeSet::from(wanted) {
            return Err(format!("the star systems are {names:?}"));
        }
        let elsewhere = (after.sites())
            .find(|site| after.place(site.of).map(|at| at.system) != Some(id(wanted[0])));
        if let Some(site) = elsewhere {
            return Err(format!("the area {} is still there", site.name));
        }
        let galaxies = after.generated_galaxies().count();
        let left = [after.markets().count(), after.lanes().count(), galaxies];
        if left != [0; 3] {
            return Err(format!(
                "markets, lanes and generated galaxies are left: {left:?}"
            ));
        }
        let lost = with(&format!("{own}{lane}"))
            .err()
            .unwrap_or_else(String::new);
        if !lost.contains("there is no system record `kjk.space:system/halvane`") {
            return Err(format!("a lane to a system that is gone says: {lost}"));
        }
        says.push(format!(
            "{}: {} star systems became {}, and {} areas became {}",
            game.key(),
            before.systems().count(),
            names.len(),
            before.sites().count(),
            after.sites().count()
        ));
    }
    Ok(says.join(". "))
}

/// The galaxy map shows what the table of the game says about its planets, and what a mod wrote
/// about one of them.
fn changed_row() -> Result<String, String> {
    let patch = r#"
schema = 1

[[records]]
record = "kjk.space:body/dantooine"
[records.fields]
name = "Dantooine Prime"

[[records]]
record = "kjk.space:look/tatooine"
[records.fields]
icon = "my_icon"
"#;
    let mut records = space_builtin::records()?;
    records.add(space_kotor::records(vfs::Game::Kotor1)?)?;
    let rows = |records: &ContentRecords| -> Result<Vec<(u8, space_api::MapRow)>, String> {
        let kept = GeneratedGalaxies::default();
        let vehicles = with_vehicles_of(records)?;
        let catalog = content_catalog::universe(records, &vehicles, &plugins()?, &kept)
            .map_err(|problems| list_problems(&problems))?;
        Ok((0..=u8::MAX)
            .filter_map(|row| Some((row, catalog.map_row(row)?.clone())))
            .collect())
    };
    let before = rows(&records)?;
    let patches = parse_record_toml(patch, "map.rec.toml")?;
    let after = rows(&records.with(&[("probe.map".into(), patches)])?)?;
    let wanted = vec![
        (
            3,
            space_api::MapRow {
                name: Some(space_api::ShownText::Text("Dantooine Prime".into())),
                ..space_api::MapRow::default()
            },
        ),
        (
            4,
            space_api::MapRow {
                icon: Some("my_icon".into()),
                ..space_api::MapRow::default()
            },
        ),
    ];
    check(
        before.is_empty() && after == wanted,
        format!("without a mod the records change {before:?}, and with it {after:?}"),
    )
}

fn orbits() -> Result<String, String> {
    let catalog = own()?;
    let place = |name: &str, ms: u64| catalog.place_mm(id(name), ms).ok_or("a place is missing");
    // The planet is 151 million km away at every moment, and is back in its place
    // after a round, also after a million rounds.
    let year = 371 * DAY_MS;
    let mut worst: f64 = 0.0;
    for step in 0..2_000_u64 {
        let ms = step * 16_033_111;
        let away = away_mm(place(PRIME, ms)?, place(SUN, ms)?);
        worst = worst.max((away - 151_000_000.0 * MM_PER_KM as f64).abs());
        let later = place(PRIME, ms + 1_000_000 * year)?;
        if later != place(PRIME, ms)? {
            return Err(format!(
                "the planet is elsewhere a million years after {ms} ms"
            ));
        }
    }
    if worst > 2.0 {
        return Err(format!("the planet is up to {worst} mm off its circle"));
    }
    // The place moves as fast as `velocity` says.
    let mut off: f64 = 0.0;
    for name in [PRIME, MOON, STATION] {
        for step in 0..500_u64 {
            let ms = 1_000 + step * 7_919_333;
            let said = catalog.velocity(id(name), ms).ok_or("no velocity")?;
            let (before, after) = (place(name, ms - 500)?, place(name, ms + 500)?);
            for axis in 0..3 {
                let moved = (after[axis] - before[axis]) as f64 / 1_000.0;
                off = off.max((moved - said[axis]).abs());
            }
        }
    }
    if off > 0.02 {
        return Err(format!("a place moves {off} m/s faster than it says"));
    }
    let speed = catalog.velocity(id(PRIME), 0).ok_or("no velocity")?;
    let speed = speed.iter().map(|part| part * part).sum::<f64>().sqrt();
    Ok(format!(
        "a planet at 151 million km and {:.1} km/s is at most {worst:.2} mm off its circle, and its speed is right to {off:.4} m/s",
        speed / 1_000.0
    ))
}

fn spaces() -> Result<String, String> {
    let catalog = own()?;
    let ms = 41 * DAY_MS;
    let station = catalog.place_mm(id(STATION), ms).ok_or("no station")?;
    let beside = |km: i64| [station[0] + km * MM_PER_KM, station[1], station[2]];
    let moon = catalog.place_mm(id(MOON), ms).ok_or("no moon")?;
    let cases = [
        ("at the station", beside(0), Some(STATION)),
        ("99 km from it", beside(99), Some(STATION)),
        ("101 km from it", beside(101), Some(PRIME)),
        ("at the moon", moon, Some(MOON)),
        (
            "a million km from the sun",
            [0, 0, 1_000_000 * MM_PER_KM],
            Some(SUN),
        ),
        ("between the planets", [0, 0, 80_000_000 * MM_PER_KM], None),
    ];
    for (place, at, wanted) in cases {
        let found = catalog.moves_with(id(HALVANE), at, ms);
        if found != wanted.map(id) {
            let found = found.and_then(|found| catalog.place(found));
            return Err(format!(
                "{place} a ship moves along with {:?}",
                found.map(|place| &place.name)
            ));
        }
    }
    Ok(format!("{} places are right", cases.len()))
}

fn modded() -> Result<String, String> {
    let patches = parse_record_toml(MOD, "records/stars.rec.toml")?;
    let records = space_builtin::records()?.with(&[("probe.stars".into(), patches)])?;
    let (before, after) = (own()?, catalog(&records)?);
    let verge = after
        .place(id("probe.stars:body/verge"))
        .ok_or("no Verge")?;
    if verge.system != id(HALVANE) {
        return Err("the planet of the mod is not in the system".into());
    }
    let site = after.sites_of(verge.id).next().ok_or("no landing site")?;
    if (site.of, site.record.module.as_str()) != (verge.id, "verge_port") {
        return Err("the area of the planet is wrong".into());
    }
    let height = |catalog: &UniverseCatalog| -> Option<f64> {
        let station = catalog.place(id(STATION))?.from_parent_mm(0);
        Some(away_mm(station, [0; 3]) / MM_PER_KM as f64)
    };
    let heights = (height(&before), height(&after));
    let (Some(14_000), Some(18_000)) = (heights.0.map(whole), heights.1.map(whole)) else {
        return Err(format!("the station is at {heights:?} km"));
    };
    // The mod changed one field, and the others are as before.
    let phase = after
        .station(id(STATION))
        .and_then(|def| def.record.orbit.clone());
    if phase.is_none_or(|orbit| orbit.phase_deg != 57.0) {
        return Err("the station lost its other fields".into());
    }
    let lone = id("probe.stars:system/lone");
    let there: Vec<InternId> = after.lanes_from(lone).map(|(_, to)| to).collect();
    if there != [id(HALVANE)] || after.lanes_from(id(HALVANE)).next().is_some() {
        return Err("the lane leads the wrong way".into());
    }
    let far = after.light_years(lone, id(HALVANE)).ok_or("no distance")?;
    Ok(format!(
        "the planet has the area `{}`, the station went from 14,000 to 18,000 km, and a lane of {far:.1} light years leads one way",
        site.record.module
    ))
}

fn on_map() -> Result<String, String> {
    let patches = parse_record_toml(ON_MAP, "records/map.rec.toml")?;
    let records = space_builtin::records()?.with(&[("probe.map".into(), patches)])?;
    let universe = Arc::new(catalog(&records)?);
    let [harbour, ruin, camp] = ["harbour", "ruin", "camp"].map(|site| {
        let site = format!("probe.map:site/{site}");
        id(&site)
    });
    let name = (universe.site(harbour)).and_then(|site| universe.site_name(site));
    if name != Some(&ShownText::Text("Verge".into())) {
        return Err(format!("the harbour is called {name:?}"));
    }
    let open = "VERGE_RUIN_OPEN";
    let trip = |global: Option<&str>, seat: u8, site: InternId| {
        site_trip(Arc::clone(&universe), global, (seat, site))
    };
    let sorted = |mut sites: Vec<InternId>| {
        sites.sort_unstable();
        sites
    };
    let to_both = |sites: Vec<InternId>| vec![(0, sites.clone()), (1, sites)];
    let (closed, opened) = (
        sorted(vec![harbour, camp]),
        sorted(vec![harbour, camp, ruin]),
    );

    // The host goes to the harbour. Its movie plays, and its area is next.
    let host = trip(None, 0, harbour)?;
    let wanted = SiteTrip {
        shown: to_both(closed.clone()),
        to: Some((0, "verge_harb".into(), "wp_landing".into())),
        movies: vec!["hyper01".into()],
        said: Vec::new(),
    };
    if host != wanted {
        return Err(format!("the host's trip to the harbour is {host:?}"));
    }
    // A guest sees the same map and goes nowhere.
    let guest = trip(None, 1, harbour)?;
    let stays = SiteTrip {
        shown: to_both(closed),
        ..SiteTrip::default()
    };
    if guest != stays {
        return Err(format!("the guest's trip to the harbour is {guest:?}"));
    }
    // The ruin is on the map only when the variable is true.
    let early = trip(None, 0, ruin)?;
    if early != stays {
        return Err(format!("the trip to the closed ruin is {early:?}"));
    }
    let late = trip(Some(open), 0, ruin)?;
    if late.shown != to_both(opened) || late.to != Some((0, "verge_ruin".into(), String::new())) {
        return Err(format!("the trip to the open ruin is {late:?}"));
    }
    // The camp has a script, which runs in place of the trip.
    let script = trip(None, 0, camp)?;
    if script.to.is_some() || script.said != ["-1"] {
        return Err(format!("the trip to the camp is {script:?}"));
    }
    Ok("the host reaches its area, a guest does not, a variable opens a site and a script takes one over".into())
}

fn whole(km: f64) -> i64 {
    km.round() as i64
}

fn wrong() -> Result<String, String> {
    for (what, text, says) in WRONG {
        let text = format!("schema = 1\n{text}\n");
        let patches = parse_record_toml(&text, "records/wrong.rec.toml")
            .map_err(|error| format!("{what}: the file cannot be read: {error}"))?;
        let records = space_builtin::records()?.with(&[("p.x".into(), patches)])?;
        let Err(found) = catalog(&records) else {
            return Err(format!("{what} is accepted"));
        };
        let named = found.contains("records/wrong.rec.toml") && found.contains("p.x");
        if !found.contains(says) || !named || found.lines().count() != 1 {
            return Err(format!("{what}: the message is\n{found}"));
        }
    }
    Ok(format!(
        "{} mistakes have one clear message each",
        WRONG.len()
    ))
}

fn plugins() -> Result<SpacePlugins, String> {
    let mut engine = EngineBuilder::new();
    space_builtin::register(&mut engine).map_err(|error| error.to_string())?;
    engine
        .system_generator(FrontierV2)
        .map_err(|error| error.to_string())?;
    Ok(SpacePlugins::of(&engine.build()))
}

/// The records of kjk with a mod's galaxy. The mod asks for the generator's version
/// `version`.
fn far(version: u32) -> Result<ContentRecords, String> {
    let text = format!(
        "schema = 1\nrecord = \"{FAR}\"\n[fields]\nname = \"Far\"\ngenerator = \"{FRONTIER}\"\n\
         generator_version = {version}\nseed = {SEED}\n"
    );
    let patches = parse_record_toml(&text, "far.rec.toml").map_err(|error| error.to_string())?;
    space_builtin::records()?.with(&[("probe".into(), patches)])
}

/// What a game keeps when it began with the galaxies of `universe` and somebody was
/// in [`SECTORS`].
fn visited(universe: &UniverseCatalog) -> GeneratedGalaxies {
    let mut kept = GeneratedGalaxies::default();
    let sectors = SECTORS.map(|sector| (InternId::of(FAR), sector));
    kept.sectors.extend(sectors);
    let made_by = universe.made_by(id(FAR));
    kept.made_by
        .extend(made_by.map(|(name, made_by)| (name.to_string(), made_by)));
    kept
}

/// What a galaxy with this generator has in [`SECTORS`].
fn galaxy(generator: &dyn SystemGenerator, seed: u32) -> Vec<GeneratedRecord> {
    (SECTORS.iter())
        .flat_map(|sector| generator.sector(FAR, seed, *sector))
        .collect()
}

/// The hash of `records`. The fields of a table go in by their names, because
/// the order in which a table keeps them depends on how the program was built.
fn digest(records: &[GeneratedRecord]) -> String {
    fn add(value: &Value, hasher: &mut blake3::Hasher) {
        match value {
            Value::Object(table) => {
                let mut fields: Vec<_> = table.iter().collect();
                fields.sort_by_key(|(name, _)| name.as_str());
                for (name, value) in fields {
                    hasher.update(name.as_bytes());
                    add(value, hasher);
                }
            }
            Value::Array(list) => list.iter().for_each(|value| add(value, hasher)),
            other => {
                hasher.update(other.to_string().as_bytes());
                hasher.update(b";");
            }
        }
    }
    let mut hasher = blake3::Hasher::new();
    for record in records {
        hasher.update(record.id.as_bytes());
        add(&record.fields, &mut hasher);
    }
    hasher.finalize().to_hex().to_string()
}

fn generated() -> Result<String, String> {
    let records = galaxy(&FrontierV1, SEED);
    if records != galaxy(&FrontierV1, SEED) {
        return Err("the same seed gives two galaxies".into());
    }
    if digest(&records) == digest(&galaxy(&FrontierV1, SEED + 1)) {
        return Err("two seeds give the same galaxy".into());
    }
    let kept = visited(&grown(
        &far(1)?,
        &plugins()?,
        &GeneratedGalaxies::default(),
    )?);
    let catalog = grown(&far(1)?, &plugins()?, &kept)?;
    let mut counts = Vec::new();
    for sector in SECTORS {
        let systems: Vec<_> = (catalog.systems())
            .filter(|system| system.record.galaxy.is_some())
            .filter(|system| sector_of(system.record.galaxy_km) == sector)
            .collect();
        for system in &systems {
            for place in &system.places {
                catalog
                    .place_mm(*place, DAY_MS)
                    .ok_or("a place is missing")?;
            }
            if systems.len() > 1 && catalog.lanes_from(system.id).next().is_none() {
                return Err(format!("no lane leads from {}", system.name));
            }
        }
        counts.push(systems.len());
    }
    let written = (records.iter())
        .filter(|record| record.id.contains(":system/"))
        .count();
    if counts.iter().sum::<usize>() != written {
        return Err("a system is outside of its sector".into());
    }
    let places: usize = (catalog.systems())
        .filter(|system| system.record.galaxy.is_some())
        .map(|system| system.places.len())
        .sum();
    Ok(format!(
        "{counts:?} systems in {} sectors, with {places} stars, planets, moons and stations",
        SECTORS.len()
    ))
}

/// A better generator that a later version of kjk could have.
pub(crate) struct FrontierV2;

impl SystemGenerator for FrontierV2 {
    fn id(&self) -> &'static str {
        FRONTIER
    }

    fn version(&self) -> u32 {
        2
    }

    fn sector(&self, galaxy: &str, seed: u32, sector: [i32; 3]) -> Vec<GeneratedRecord> {
        FrontierV1.sector(galaxy, seed ^ 0x55, sector)
    }
}

/// The first version of the generator still writes what it wrote when kjk was
/// released with it.
fn versions() -> Result<String, String> {
    let generators = plugins()?.generators;
    if generators.versions(FRONTIER) != [1, 2] {
        return Err("the engine has not both versions".into());
    }
    let of = |version: u32| -> Result<String, String> {
        let generator: &Arc<dyn SystemGenerator> =
            (generators.get(FRONTIER, version)).ok_or("a version is missing")?;
        Ok(digest(&galaxy(generator.as_ref(), SEED)))
    };
    let (old, new) = (of(1)?, of(2)?);
    if old == new {
        return Err("both versions give the same galaxy".into());
    }
    if old != FIRST_VERSION {
        return Err(format!(
            "the first version writes another galaxy than it was released with: {old}"
        ));
    }
    Ok(format!("version 1 still writes {}", &old[..16]))
}

/// A game begins in a galaxy of the generator's first version. It is saved and loaded
/// in a newer program, where the mod asks for the second version. The game still has
/// its own galaxy, and a new game has the other one.
fn old_save() -> Result<String, String> {
    let nothing = GeneratedGalaxies::default();
    let first = grown(&far(1)?, &plugins()?, &nothing)?;
    let later = grown(&far(2)?, &plugins()?, &nothing)?;
    let before = grown(&far(1)?, &plugins()?, &visited(&first))?;
    let was = visited(&first);
    let kept = galaxies_after_a_load(Arc::new(first), was, Arc::new(later.clone()))?;
    let after = grown(&far(2)?, &plugins()?, &kept)?;
    if after != before {
        return Err(format!("the saved game has another galaxy now: {kept:?}"));
    }
    let new_game = grown(&far(2)?, &plugins()?, &visited(&later))?;
    if new_game == before {
        return Err("a new game has the galaxy of the old version".into());
    }
    // A program without the first version says so.
    let mut engine = EngineBuilder::new();
    (engine.system_generator(FrontierV2)).map_err(|error| error.to_string())?;
    let without = grown(&far(2)?, engine.registry(), &kept);
    let wanted = format!("the saved game needs version 1 of the generator `{FRONTIER}`");
    match without {
        Err(says) if says.contains(&wanted) => {}
        other => return Err(format!("without the old generator: {other:?}")),
    }
    // The mod is gone, and the game keeps its galaxy for when the mod comes back.
    let gone = grown(&space_builtin::records()?, &plugins()?, &kept)?;
    if (gone.galaxies()).any(|galaxy| galaxy.id == id(FAR)) {
        return Err("the galaxy of a mod that is gone is still there".into());
    }
    let count = |catalog: &UniverseCatalog| {
        (catalog.systems())
            .filter(|system| system.record.galaxy.is_some())
            .count()
    };
    Ok(format!(
        "the {} systems of the save are the same, and a new game has {} others",
        count(&after),
        count(&new_game)
    ))
}
