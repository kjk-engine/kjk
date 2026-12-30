//! Checks of engines that have only some of the crates with vehicles and star systems.

use record::{ContentRecords, list_problems, own_records, parse_record_toml};
use sim::probe::{Checks, check};
use sim_core::InternId;
use sim_world::engine::{Engine, EngineBuilder, EngineError, NativePlugin, Register};
use space_api::{GeneratedGalaxies, SpacePlugins, UniverseCatalog};
use vehicle_api::{VehicleCatalog, VehicleModels};
use vfs::Game;

const GAMES: [Game; 3] = [Game::Kotor1, Game::Kotor2, Game::JediAcademy];

/// Halvane comes with kjk and is in every game. Taris is in KOTOR only, and Peragus is in
/// KOTOR 2 only.
const HALVANE: &str = "kjk.space:system/halvane";
const PLACES: [&str; 3] = [
    HALVANE,
    "kjk.space:system/taris",
    "kjk.space:system/peragus",
];

/// A mod that needs nothing of kjk: a system with a star and a planet.
const MOD: &str = r#"
schema = 1

[[records]]
record = "probe.alone:system/lone"
[records.fields]
name = "Lone"
galaxy_km = [212_000_000_000_000_000, -83_900_000_000_000_000, 1_100_000_000_000_000]
stars = ["probe.alone:body/lone_sun"]

[[records]]
record = "probe.alone:body/lone_sun"
[records.fields]
name = "Lone"
kind = "star"
radius_km = 500_000

[[records]]
record = "probe.alone:body/verge"
[records.fields]
name = "Verge"
kind = "planet"
parent = "probe.alone:body/lone_sun"
radius_km = 5_000
orbit = { radius_km = 240_000_000, period_days = 700 }
"#;

/// The id and the version of the crate [`dunes`], and the star system that it brings.
pub const DUNES: (&str, &str) = ("probe.alone", "7");
pub const LONE: &str = "probe.alone:system/lone";

/// The crate of a project outside of kjk. It brings the records of [`MOD`].
pub fn dunes(engine: &mut EngineBuilder) -> Result<(), EngineError> {
    let (id, version) = DUNES;
    engine.plugin(NativePlugin {
        id,
        version,
        several_cells: true,
    })?;
    own_records(id, &[("dunes.rec.toml", MOD)])
        .and_then(|own| engine.registry::<ContentRecords>().add(own))
        .map_err(|why| EngineError::Wrong {
            id: id.to_string(),
            why,
        })
}

/// Whether `engine` has the crate [`dunes`]: its version for the other players and its records.
pub fn has_dunes(engine: &Engine) -> Result<bool, String> {
    let (id, version) = DUNES;
    let versions = engine.combat_modes().mode_versions();
    let is_told = versions.contains(&(id.to_string(), version.to_string()));
    let (_, universe) = content(engine, Game::Kotor1, None)?;
    Ok(is_told && universe.system(InternId::of(LONE)).is_some())
}

/// A program can have the vehicles of kjk and a crate of a project. It says so when a crate is
/// there twice.
fn with_own_crate() -> Result<String, String> {
    let engine = Engine::of([vehicle_builtin::register, dunes]).map_err(|why| why.to_string())?;
    let (vehicles, universe) = content(&engine, Game::Kotor1, None)?;
    let (vehicles, systems) = (vehicles.vehicles().count(), universe.systems().count());
    let same: [Register; 2] = [dunes, dunes];
    let twice = Engine::of(same).err();
    let twice = twice.map_or_else(String::new, |why| why.to_string());
    check(
        vehicles > 0 && systems == 1 && has_dunes(&engine)? && twice.contains(DUNES.0),
        format!("{vehicles} vehicles and {systems} star system. The same crate twice: {twice:?}"),
    )
}

/// What a level of `game` gets from `engine` and from the mod `text`.
fn content(
    engine: &Engine,
    game: Game,
    text: Option<&str>,
) -> Result<(VehicleCatalog, UniverseCatalog), String> {
    let mut records: ContentRecords = content_catalog::records_of(engine, game)?;
    if let Some(text) = text {
        let own = parse_record_toml(text, "mod.rec.toml")?;
        records = records.with(&[("probe.alone".to_string(), own)])?;
    }
    let none = VehicleModels::default();
    let models = engine.registry::<VehicleModels>().unwrap_or(&none);
    let vehicles =
        content_catalog::vehicles(&records, models).map_err(|problems| list_problems(&problems))?;
    let plugins = SpacePlugins::of(engine);
    let kept = GeneratedGalaxies::default();
    let universe = content_catalog::universe(&records, &vehicles, &plugins, &kept)
        .map_err(|problems| list_problems(&problems))?;
    Ok((vehicles, universe))
}

/// A program without any of the crates has no vehicles and no star systems, and a mod can add a
/// star system to it.
fn nothing() -> Result<String, String> {
    let engine = EngineBuilder::new().build();
    let mut counts = Vec::new();
    for game in GAMES {
        let (vehicles, universe) = content(&engine, game, None)?;
        counts.push(vehicles.vehicles().count() + universe.systems().count());
    }
    let (_, universe) = content(&engine, Game::Kotor1, Some(MOD))?;
    let systems = universe.systems().count();
    check(
        counts == [0; 3] && systems == 1,
        format!(
            "without a mod the three games have {counts:?} vehicles and systems, and with it {systems}"
        ),
    )
}

/// A program can have the vehicles of kjk without the star systems.
fn only_vehicles() -> Result<String, String> {
    let mut engine = EngineBuilder::new();
    vehicle_builtin::register(&mut engine).map_err(|error| error.to_string())?;
    let (vehicles, universe) = content(&engine.build(), Game::Kotor2, None)?;
    let (vehicles, systems) = (vehicles.vehicles().count(), universe.systems().count());
    check(
        vehicles > 0 && systems == 0,
        format!("{vehicles} vehicles and {systems} star systems"),
    )
}

/// With all of the crates, each game has its own planets and the system of kjk.
fn planets() -> Result<String, String> {
    let mut engine = EngineBuilder::new();
    vehicle_builtin::register(&mut engine)
        .and_then(|()| space_builtin::register(&mut engine))
        .and_then(|()| space_kotor::register(&mut engine))
        .map_err(|error| error.to_string())?;
    let engine = engine.build();
    let mut found = Vec::new();
    for game in GAMES {
        let (_, universe) = content(&engine, game, None)?;
        found.push(PLACES.map(|name| universe.system(InternId::of(name)).is_some()));
    }
    check(
        found
            == [
                [true, true, false],
                [true, false, true],
                [true, false, false],
            ],
        format!("KOTOR, KOTOR 2 and Jedi Academy have {PLACES:?}: {found:?}"),
    )
}

/// The version of a crate of another project goes into recordings and into what two players compare
/// before they play together. The version of kjk covers the crates of kjk. A crate that works in one
/// area only is named when a world with several areas begins.
fn versions() -> Result<String, String> {
    let dunes = NativePlugin {
        id: "probe.dunes",
        version: "7",
        several_cells: false,
    };
    let mut engine = EngineBuilder::new();
    vehicle_builtin::register(&mut engine)
        .and_then(|()| engine.plugin(dunes.clone()))
        .map_err(|error| error.to_string())?;
    let twice = engine.plugin(dunes).err().map(|error| error.to_string());
    let engine = engine.build();
    let versions = engine.combat_modes().mode_versions();
    let refused = engine.check_several_cells().err();
    let names =
        |text: &Option<String>| (text.as_ref()).is_some_and(|text| text.contains("probe.dunes"));
    check(
        versions == [("probe.dunes".to_string(), "7".to_string())]
            && names(&twice)
            && names(&refused),
        format!(
            "the versions are {versions:?}. A second one with the same id: {twice:?}. Several areas: {refused:?}"
        ),
    )
}

/// The probe group `engine parts`.
pub fn probes() -> Checks {
    vec![
        ("a program without vehicles and star systems", nothing()),
        ("a program with vehicles only", only_vehicles()),
        ("the planets of each game", planets()),
        ("the version of a crate of another project", versions()),
        ("a program with a crate of a project", with_own_crate()),
    ]
}
