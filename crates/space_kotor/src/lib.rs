//! The star systems of KOTOR and KOTOR 2.
//!
//! [`register`] adds them to an engine. Each of the two games then has its own planets.
//!
//! Each game has a record file with its planets, moons and stations, and with the
//! areas where the party can arrive. The records have the same form as those of a
//! mod, so a mod can add a moon to Dantooine or move Citadel Station.
//!
//! The scripts of the games say where the party goes from the galaxy map. The planets of
//! the map are the rows of `planetary.2da`, and `map_rows` says which row a place has. No
//! site of these records asks for a place on the galaxy map, so the map shows every planet
//! once.
//!
//! The Ebon Hawk, the Leviathan, the Harbinger and the Ravager are ships and no
//! stations. They are not in the records yet.

use record::{ContentRecords, GameRecords, own_records};
use sim_world::engine::{EngineBuilder, EngineError, NativePlugin};
use vfs::Game;

/// The owner in the ids of the records of this crate.
pub const OWNER: &str = "kjk.space";

const KOTOR: (&str, &str) = ("k1.rec.toml", include_str!("../records/k1.rec.toml"));
const TSL: (&str, &str) = ("tsl.rec.toml", include_str!("../records/tsl.rec.toml"));

/// The name of this crate in an engine. Its records belong to `kjk.space` all the same
/// ([`OWNER`]), so that a mod names the planets of the games in the same way as those of kjk.
const PLUGIN: &str = "kjk.space_kotor";

/// It goes up when a record of this crate changes how the game plays. Players
/// with different versions cannot play together.
pub const VERSION: &str = "1.0.0";

/// Adds the star systems of both games to an engine.
pub fn register(engine: &mut EngineBuilder) -> Result<(), EngineError> {
    engine.plugin(NativePlugin {
        id: PLUGIN,
        version: VERSION,
        several_cells: true,
    })?;
    for game in [Game::Kotor1, Game::Kotor2] {
        records(game)
            .and_then(|own| engine.registry::<GameRecords>().add(game, own))
            .map_err(|why| EngineError::Wrong {
                id: PLUGIN.to_string(),
                why,
            })?;
    }
    Ok(())
}

/// The records of the star systems of `game`. Jedi Academy has none.
pub fn records(game: Game) -> Result<ContentRecords, String> {
    match game {
        Game::Kotor1 => own_records(OWNER, &[KOTOR]),
        Game::Kotor2 => own_records(OWNER, &[TSL]),
        Game::JediAcademy => Ok(ContentRecords::default()),
    }
}
