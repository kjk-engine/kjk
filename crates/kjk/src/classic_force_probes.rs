//! The probes of Force powers in Classic combat with each game's own scripts
//! (`kjk sim probes --only "classic force scripts"`,
//! `::sim_probes::force_probes::classic`). A game without an install is skipped.

use sim::probe::Checks;

use crate::scenes::Stage;

/// A module of each game. Any module has the scripts of every power.
const GAMES: [(vfs::Game, &str, &str, &str); 2] = [
    (vfs::Game::Kotor1, "k1", "end_m01aa", "K1's scripts"),
    (vfs::Game::Kotor2, "tsl", "202tel", "TSL's scripts"),
];

pub fn probes() -> Checks {
    let discovery = kjk_game::discover();
    GAMES
        .into_iter()
        .flat_map(|(game, key, module, name)| {
            if discovery.get(game).is_none() {
                return vec![(name, Ok("skipped: no install".into()))];
            }
            let checks = Stage::new(&discovery, key, module, &[])
                .and_then(|stage| ::sim_probes::force_probes::classic::game_probes(&stage.level));
            match checks {
                Ok(checks) => (checks.into_iter())
                    .map(|(power, found)| {
                        let told = |said: String| format!("{power}: {said}");
                        (name, found.map(told).map_err(told))
                    })
                    .collect(),
                Err(error) => vec![(name, Err(error))],
            }
        })
        .collect()
}
