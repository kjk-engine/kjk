//! The star systems of KOTOR and KOTOR 2.
//!
//! Each game has a record file with its planets, moons and stations, and with the
//! areas where the party can arrive. The records have the same form as those of a
//! mod, so a mod can add a moon to Dantooine or move Citadel Station.
//!
//! The galaxy map of the two games still reads `planetary.2da`, and the scripts of
//! the games still say where the party goes. No site of these records asks for a
//! place on the galaxy map, so the map shows every planet once.
//!
//! The Ebon Hawk, the Leviathan, the Harbinger and the Ravager are ships and no
//! stations. They are not in the records yet.

use record::{ContentRecords, own_records};
use vfs::Game;

/// The owner in the ids of the records of this crate.
pub const OWNER: &str = "kjk.space";

const KOTOR: (&str, &str) = ("k1.rec.toml", include_str!("../records/k1.rec.toml"));
const TSL: (&str, &str) = ("tsl.rec.toml", include_str!("../records/tsl.rec.toml"));

/// The records of the star systems of `game`. Jedi Academy has none.
pub fn records(game: Game) -> Result<ContentRecords, String> {
    match game {
        Game::Kotor1 => own_records(OWNER, &[KOTOR]),
        Game::Kotor2 => own_records(OWNER, &[TSL]),
        Game::JediAcademy => Ok(ContentRecords::default()),
    }
}
