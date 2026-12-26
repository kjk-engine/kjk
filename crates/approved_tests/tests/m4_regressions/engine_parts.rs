//! A program can leave out the crates that bring the vehicles and the star systems of kjk.

use rules::audit::{WORKSPACE_MANIFEST, foreign_dependencies};

/// The crates that bring them.
const PARTS: [&str; 3] = ["vehicle_builtin", "space_builtin", "space_kotor"];

/// The libraries that work with every engine.
const LIBRARIES: [&str; 2] = ["crates/game/Cargo.toml", "crates/studio_core/Cargo.toml"];

/// Without these crates a level has no vehicles and no star systems but those of mods. With
/// them each game has its own planets.
#[test]
fn an_engine_can_leave_out_vehicles_and_star_systems() {
    crate::all_pass(vehicle_probes::engine_parts::probes());
}

/// Only the programs name these crates.
#[test]
fn the_libraries_name_no_part_of_an_engine() {
    let read = |path: &str| {
        let path = approved_tests::workspace().join(path);
        std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
    };
    let workspace = read(WORKSPACE_MANIFEST);
    for library in LIBRARIES {
        let named = foreign_dependencies(&read(library), &workspace, &[])
            .unwrap_or_else(|error| panic!("{library}: {error}"));
        let parts: Vec<_> = (named.iter())
            .filter(|dependency| PARTS.contains(&dependency.name.as_str()))
            .collect();
        assert!(parts.is_empty(), "{library} depends on {parts:?}");
    }
}
