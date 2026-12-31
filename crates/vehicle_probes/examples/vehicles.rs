//! Runs the probes of vehicles alone, without the game:
//! `cargo run --release -p vehicle_probes --example vehicles`
//!
//! The names of groups behind `--` run only those, such as `-- hover ships`. A name that no group
//! has is an error. With `--need-games` a check that is skipped because KOTOR is missing fails.

use std::process::ExitCode;

use sim::probe::{Checks, all_fit, not_skipped};

fn main() -> ExitCode {
    #[allow(clippy::type_complexity)]
    let groups: &[(&str, fn() -> Checks)] = &[
        ("seats", vehicle_probes::seats),
        ("hover", vehicle_probes::hover),
        ("wheels and legs", vehicle_probes::rolling::probes),
        ("mounts", vehicle_probes::mounts::probes),
        ("run over", vehicle_probes::run_over::probes),
        ("people and vehicles", vehicle_probes::on_foot::probes),
        ("vehicle orders", vehicle_probes::crew_orders::probes),
        ("dunes", || {
            let games = vfs::discover(|name| std::env::var(name).ok());
            vehicle_probes::dunes::probes(&games)
        }),
        ("ships", vehicle_probes::ships),
        ("ships in air", vehicle_probes::air::probes),
        ("docks", vehicle_probes::docks::probes),
        ("baked shapes", vehicle_probes::baked::probes),
        ("vehicle guns", vehicle_probes::guns::probes),
        ("fair hits", vehicle_probes::fair::probes),
        ("shields and armour", vehicle_probes::shields::probes),
        ("vehicle events", vehicle_probes::news::probes),
        ("part functions", vehicle_probes::hooks::probes),
        ("vehicles of mods", vehicle_probes::orders::probes),
        ("space objects", vehicle_probes::objects::probes),
        ("tow lines", vehicle_probes::tows::probes),
        ("components of mods", vehicle_probes::components::probes),
        (
            "seats and ports of factions",
            vehicle_probes::members::probes,
        ),
        ("scripts and vehicles", vehicle_probes::scripts::probes),
        ("mods and AI pilots", vehicle_probes::plans::probes),
        ("mods and space", vehicle_probes::providers::probes),
        ("sensors", vehicle_probes::sensors::probes),
        ("locked seats", vehicle_probes::locks::probes),
        ("missiles", vehicle_probes::missiles::probes),
        ("parts and power", vehicle_probes::parts::probes),
        ("vehicle editor", vehicle_probes::editor::probes),
        ("limits of records", vehicle_probes::limits::probes),
        ("vehicle pilots", vehicle_probes::pilots::probes),
        ("choices of pilots", vehicle_probes::choices::probes),
        ("simple detail", vehicle_probes::detail::probes),
        ("quick fights", vehicle_probes::matchups::probes),
        ("large battles", vehicle_probes::large_battles::probes),
        ("engine parts", vehicle_probes::engine_parts::probes),
        ("turrets", vehicle_probes::turrets::probes),
        (
            "fixed guns and droids",
            vehicle_probes::emplacements::probes,
        ),
        ("crews and repairs", vehicle_probes::repairs::probes),
        ("helm", vehicle_probes::helm::probes),
        ("travel", vehicle_probes::travel::probes),
        ("landing", vehicle_probes::landing::probes),
        ("duels between ships", vehicle_probes::duels::probes),
        ("decks", vehicle_probes::decks::probes),
        ("ramps", vehicle_probes::ramps::probes),
        ("ports into areas", vehicle_probes::ports::probes),
        ("areas inside of ships", vehicle_probes::ship_areas::probes),
        ("ships of the story", vehicle_probes::story_ships::probes),
        ("forced docks", vehicle_probes::forced::probes),
        ("escape pods", vehicle_probes::pods::probes),
        ("a raid", vehicle_probes::raid::probes),
        ("ships that are taken", vehicle_probes::captures::probes),
        ("six travellers", vehicle_probes::travellers::probes),
        ("two universes", vehicle_probes::handoffs::probes),
        ("money between universes", vehicle_probes::purses::probes),
        ("jumps between servers", vehicle_probes::journeys::probes),
        ("new players", vehicle_probes::newcomers::probes),
        ("sleeping players", vehicle_probes::guests::probes),
        ("saved universes", vehicle_probes::storage::probes),
        ("traffic", vehicle_probes::traffic::probes),
        (
            "traffic near a player",
            vehicle_probes::traffic::near_probes,
        ),
        ("raids near a player", vehicle_probes::traffic::war_probes),
        ("points of interest", vehicle_probes::places::probes),
        ("squads", vehicle_probes::squads::probes),
        ("ship fights", vehicle_probes::encounters::probes),
        ("voyage", vehicle_probes::voyage::probes),
        ("space cells", vehicle_probes::regions::probes),
        ("vehicle network", vehicle_probes::network::probes),
        ("vehicle crew", vehicle_probes::crew::probes),
        ("a crew in a fight", vehicle_probes::hawk::probes),
        ("docking as a group", vehicle_probes::boarding::probes),
        ("six pilots", vehicle_probes::squadron::probes),
        ("far ships", vehicle_probes::far_ships::probes),
        ("unknown ships", vehicle_probes::unknown_ships::probes),
        (
            "hosts of unknown ships",
            vehicle_probes::unknown_ships::host_probes,
        ),
        ("a hostile client in space", vehicle_probes::liars::probes),
        ("rooms in ships", vehicle_probes::rooms::probes),
        ("star systems", vehicle_probes::systems::probes),
        ("generated systems", vehicle_probes::charts::probes),
    ];
    let mut wanted: Vec<String> = std::env::args().skip(1).collect();
    let before = wanted.len();
    wanted.retain(|name| name != "--need-games");
    let needs_games = wanted.len() < before;
    if let Err(why) = all_fit(&wanted, |name| {
        groups.iter().any(|(group, _)| *group == name)
    }) {
        eprintln!("{why}");
        return ExitCode::FAILURE;
    }
    let mut passed = true;
    for &(group, checks) in groups {
        if !wanted.is_empty() && !wanted.iter().any(|name| name == group) {
            continue;
        }
        println!("{group}");
        for (name, result) in checks() {
            let result = if needs_games {
                not_skipped(result)
            } else {
                result
            };
            let (word, said) = match &result {
                Ok(said) => ("pass", said),
                Err(said) => ("FAIL", said),
            };
            println!("  {word}  {name}: {said}");
            passed &= result.is_ok();
        }
    }
    if passed {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
