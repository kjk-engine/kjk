//! The areas of KOTOR on a server without a window (`server_port::files`, docs/SERVER.md). The
//! server reads them by itself, and a player's game has to load the same ones. The checks need
//! the files of both games.

use std::sync::Arc;
use std::time::Instant;

use kjk_game::lifecycle::Installer;
use server_port::cells::{Area, areas, with_modules};
use server_port::files::{AreaFiles, Kotor, planned};
use sim::motion::AnimTable;
use sim::probe::{Checks, check};
use space_api::SpacePlugins;
use vehicle_api::VehicleModels;
use vfs::Game;

/// So many areas are loaded at the same time.
const AT_ONCE: usize = 3;

/// The ports of a server whose settings name both games and change nothing else.
fn ports() -> Result<server_port::Ports, String> {
    let engine = crate::engine();
    let models = engine.registry::<VehicleModels>().cloned();
    let content = server_port::Content {
        game: Game::Kotor1,
        records: content_catalog::records_of(engine, Game::Kotor1)?,
        vehicles: &models.unwrap_or_else(VehicleModels::default),
        space: &SpacePlugins::of(engine),
        area: None,
    };
    server_port::Ports::beside_areas(content, Arc::new(AnimTable::stand_in()))
}

/// How long the server took for `area`, in seconds. It is an error when its level is not the one
/// of the game.
fn same(server: &Kotor, game: &Installer, area: &Area) -> Result<f64, String> {
    let request = area.request(Game::Kotor1.key());
    let begun = Instant::now();
    let own = server.level(&request)?;
    let own_digest = own.digest();
    let took = begun.elapsed().as_secs_f64();
    let other = game.prepare(&planned(&request), false)?.plan.level;
    if own_digest == other.digest() {
        return Ok(took);
    }
    Err(format!(
        "{}: the server has {}, and the game has {}",
        area.module,
        own.digest_parts(),
        other.digest_parts()
    ))
}

/// Every area is the same on the server and in the game. Ships can land in some of them, and the
/// players go into the others through doors.
fn all_areas() -> Result<String, String> {
    let discovery = kjk_game::discover();
    let folders = [Game::Kotor1, Game::Kotor2].map(|game| discovery.get(game));
    let [Some(one), Some(two)] = folders else {
        return Ok("skipped, because this computer does not have both games".to_string());
    };
    let begun = Instant::now();
    let ports = ports()?;
    let server = Kotor::open([&one.root, &two.root], &ports)?;
    let server = server.with_areas(crate::engine().registry());
    let opened = begun.elapsed().as_secs_f64();
    let anims = Arc::new(AnimTable::stand_in());
    let game = Installer::new(&discovery, Game::Kotor1, anims)?.in_space();
    let areas = areas(ports.stars(), "");
    let landings = areas.len();
    let gone: Vec<&str> = (areas.iter())
        .map(|area| area.module.as_str())
        .filter(|module| !server.has(module))
        .collect();
    let areas = with_modules(areas.clone(), &server.modules());
    let (mut slowest, mut wrong) = (0.0, Vec::new());
    for some in areas.chunks(AT_ONCE) {
        let (server, game) = (&server, &game);
        let took: Vec<Result<f64, String>> = std::thread::scope(|scope| {
            let loads = some
                .iter()
                .map(|area| scope.spawn(move || same(server, game, area)));
            let loads: Vec<_> = loads.collect();
            (loads.into_iter())
                .map(|load| {
                    let loaded = load.join();
                    loaded.unwrap_or_else(|_| Err("the load panicked".to_string()))
                })
                .collect()
        });
        for one in took {
            match one {
                Ok(took) => slowest = f64::max(slowest, took),
                Err(why) => wrong.push(why),
            }
        }
    }
    check(
        landings > 0 && areas.len() > landings && gone.is_empty() && wrong.is_empty(),
        format!(
            "the server opened both games in {opened:.1} s. Ships can land in {landings} of {} areas, and the slowest one took {slowest:.1} s to load. The game does not have {gone:?}. Different: {wrong:?}",
            areas.len()
        ),
    )
}

pub fn probes() -> Checks {
    vec![(
        "every area is the same on a server and in the game",
        all_areas(),
    )]
}
