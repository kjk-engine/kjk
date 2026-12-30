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
//! stations. Each has a file of its own, and its inside is the area of the game that shows it.
//! The sites say which variable of the scripts tells where the Ebon Hawk is (`story_ships`). A
//! campaign with flights then has this ship. The other three are there for mods.
//!
//! The Star Forge, Yavin Station, Citadel Station and the mine of Peragus are stations with a hull.
//! Each has a file of its own with this hull and with a port that leads into one of its areas. The
//! games have no model of these stations, so the hulls consist of simple shapes.
//!
//! None of the four areas has an airlock that the story does not need itself. So each of them has a
//! file in the folder `areas` that puts a short airlock with a closed hatch in front of a wall. The
//! airlocks are there only in a world with flights ([`SpaceAreas`]). They use textures that the
//! areas have already.

use record::{ContentRecords, GameRecords, SpaceAreas, own_records};
use sim_world::engine::{EngineBuilder, EngineError, NativePlugin};
use vfs::Game;

/// The owner in the ids of the records of this crate.
pub const OWNER: &str = "kjk.space";

const KOTOR: (&str, &str) = ("k1.rec.toml", include_str!("../records/k1.rec.toml"));
const TSL: (&str, &str) = ("tsl.rec.toml", include_str!("../records/tsl.rec.toml"));

const EBON_HAWK: (&str, &str) = (
    "ebon_hawk.rec.toml",
    include_str!("../records/ebon_hawk.rec.toml"),
);
const CAPITAL_SPACE: (&str, &str) = (
    "capital_space.rec.toml",
    include_str!("../records/capital_space.rec.toml"),
);
const LEVIATHAN: (&str, &str) = (
    "leviathan.rec.toml",
    include_str!("../records/leviathan.rec.toml"),
);
const HARBINGER: (&str, &str) = (
    "harbinger.rec.toml",
    include_str!("../records/harbinger.rec.toml"),
);
const RAVAGER: (&str, &str) = (
    "ravager.rec.toml",
    include_str!("../records/ravager.rec.toml"),
);

const STAR_FORGE: (&str, &str) = (
    "star_forge.rec.toml",
    include_str!("../records/star_forge.rec.toml"),
);
const YAVIN_STATION: (&str, &str) = (
    "yavin_station.rec.toml",
    include_str!("../records/yavin_station.rec.toml"),
);
const PERAGUS_MINE: (&str, &str) = (
    "peragus_mine.rec.toml",
    include_str!("../records/peragus_mine.rec.toml"),
);
const CITADEL_STATION: (&str, &str) = (
    "citadel_station.rec.toml",
    include_str!("../records/citadel_station.rec.toml"),
);

/// The airlocks in the areas of KOTOR and of KOTOR 2.
const AREAS: [(Game, [&str; 2]); 2] = [
    (
        Game::Kotor1,
        [
            include_str!("../areas/liv_m99aa.toml"),
            include_str!("../areas/sta_m45aa.toml"),
        ],
    ),
    (
        Game::Kotor2,
        [
            include_str!("../areas/101per.toml"),
            include_str!("../areas/201tel.toml"),
        ],
    ),
];

/// What the record of the Ebon Hawk says in KOTOR, and what it says in KOTOR 2. The first pair is
/// the area inside of the ship, which has the same rooms in both games. The second one is the
/// line of the talk table with the name of the ship.
const HAWK_IN_TSL: [(&str, &str); 2] = [
    ("\"ebo_m12aa\"", "\"003ebo\""),
    ("strref = 33570", "strref = 112771"),
];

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
    let wrong = |why| EngineError::Wrong {
        id: PLUGIN.to_string(),
        why,
    };
    for game in [Game::Kotor1, Game::Kotor2] {
        records(game)
            .and_then(|own| engine.registry::<GameRecords>().add(game, own))
            .map_err(wrong)?;
    }
    for (game, texts) in AREAS {
        let areas = engine.registry::<SpaceAreas>();
        areas.add(game, &texts).map_err(wrong)?;
    }
    Ok(())
}

/// The records of the star systems and the ships of `game`. Jedi Academy has none.
pub fn records(game: Game) -> Result<ContentRecords, String> {
    match game {
        Game::Kotor1 => {
            let stations = [KOTOR, STAR_FORGE, YAVIN_STATION];
            let ships = [EBON_HAWK, CAPITAL_SPACE, LEVIATHAN];
            own_records(OWNER, &[stations, ships].concat())
        }
        Game::Kotor2 => {
            let (name, text) = EBON_HAWK;
            let hawk = (HAWK_IN_TSL.iter())
                .fold(text.to_string(), |text, (from, to)| text.replace(from, to));
            let mut files = vec![TSL, PERAGUS_MINE, CITADEL_STATION];
            files.extend([(name, &*hawk), CAPITAL_SPACE, HARBINGER, RAVAGER]);
            own_records(OWNER, &files)
        }
        Game::JediAcademy => Ok(ContentRecords::default()),
    }
}
