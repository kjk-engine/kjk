//! The crate of a project outside of kjk, for checks of engines and of programs.

use record::{ContentRecords, own_records};
use sim_world::engine::{EngineBuilder, EngineError, NativePlugin};

/// A mod that needs nothing of kjk: a system with a star and a planet.
pub const MOD: &str = r#"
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
