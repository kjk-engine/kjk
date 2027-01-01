//! What the checks in `vehicle_probes::systems` and in other crates begin with.

use record::{ContentRecords, list_problems, parse_record_toml};
use sim_core::InternId;
use sim_world::engine::EngineBuilder;
use space_api::{
    GeneratedGalaxies, GeneratedRecord, SpaceEngine, SpacePlugins, SystemGenerator, UniverseCatalog,
};
use space_builtin::FrontierV1;
use vehicle_api::VehicleCatalog;

pub const FRONTIER: &str = "kjk.space:frontier";

pub const FAR: &str = "probe:galaxy/far";

/// Which seed and which sectors the checks of the generator use.
pub const SEED: u32 = 77;

pub const SECTORS: [[i32; 3]; 5] = [[0, 0, 0], [1, 0, 0], [-1, 0, 0], [0, -4, 1], [12, 7, -3]];

/// The star systems of KOTOR beside those of kjk.
pub fn kotor() -> Result<UniverseCatalog, String> {
    let mut records = space_builtin::records()?;
    records.add(space_kotor::records(vfs::Game::Kotor1)?)?;
    catalog(&records)
}

pub fn catalog(records: &ContentRecords) -> Result<UniverseCatalog, String> {
    grown(records, &plugins()?, &GeneratedGalaxies::default())
}

/// The vehicles of kjk with those of `records`, such as the hulls of stations.
pub fn with_vehicles_of(records: &ContentRecords) -> Result<VehicleCatalog, String> {
    let mut all = crate::builtin()?.records()?;
    all.add(records.clone())?;
    crate::checked(&all)
}

/// The star systems of `records` with those that `plugins` make for a game that
/// keeps `kept`.
pub fn grown(
    records: &ContentRecords,
    plugins: &SpacePlugins,
    kept: &GeneratedGalaxies,
) -> Result<UniverseCatalog, String> {
    space_builtin::catalog(records, &with_vehicles_of(records)?, plugins, kept)
        .map_err(|problems| list_problems(&problems))
}

pub fn id(name: &str) -> InternId {
    InternId::of(name)
}

pub fn plugins() -> Result<SpacePlugins, String> {
    let mut engine = EngineBuilder::new();
    space_builtin::register(&mut engine).map_err(|error| error.to_string())?;
    engine
        .system_generator(FrontierV2)
        .map_err(|error| error.to_string())?;
    Ok(SpacePlugins::of(&engine.build()))
}

/// The records of kjk with a mod's galaxy. The mod asks for the generator's version
/// `version`.
pub fn far(version: u32) -> Result<ContentRecords, String> {
    let text = format!(
        "schema = 1\nrecord = \"{FAR}\"\n[fields]\nname = \"Far\"\ngenerator = \"{FRONTIER}\"\n\
         generator_version = {version}\nseed = {SEED}\n"
    );
    let patches = parse_record_toml(&text, "far.rec.toml").map_err(|error| error.to_string())?;
    space_builtin::records()?.with(&[("probe".into(), patches)])
}

/// What a galaxy with this generator has in [`SECTORS`].
pub fn galaxy(generator: &dyn SystemGenerator, seed: u32) -> Vec<GeneratedRecord> {
    (SECTORS.iter())
        .flat_map(|sector| generator.sector(FAR, seed, *sector))
        .collect()
}

/// A better generator that a later version of kjk could have.
pub struct FrontierV2;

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
