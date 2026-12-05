//! The areas of the sim (`docs/SIM.md`, section "Areas"). The first test
//! counts the references between the areas of `crates/sim/src` and compares
//! them with `data/sim-area-edges.json`. The second test runs the counter on
//! a small made-up crate.

use approved_tests::sim_areas::{self, AREAS_FILE, Areas, EDGES_FILE, SIM_SOURCE};

fn read(relative: &str) -> String {
    let path = approved_tests::workspace().join(relative);
    std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("{relative}: {error}"))
}

/// Every file under `crates/sim/src` has an area, every path resolves, and
/// the counts of references between `combat`, `move_ja` and `world_kotor`
/// are the pinned ones. Run with `--nocapture` to print the whole table.
#[test]
fn sim_area_edges() {
    let areas = Areas::parse(&read(AREAS_FILE)).expect("the table of areas is valid");
    let names = areas.names();
    let files = sim_areas::read_tree(&approved_tests::workspace().join(SIM_SOURCE))
        .expect("the sim's source is readable");
    let census = sim_areas::census(&areas, &files)
        .unwrap_or_else(|problems| panic!("\n{}\n", problems.join("\n")));
    println!("{}", census.table(&names));
    let problems = census.check(&names, &read(EDGES_FILE));
    assert!(
        problems.is_empty(),
        "\n{}\n\nToday's counts, written as {EDGES_FILE}:\n{}",
        problems.join("\n"),
        census.pins_json(&names)
    );
}

/// The areas of the made-up crate.
const MADE_UP_AREAS: &str = r#"{
    "probes": [],
    "areas": {
        "combat": ["combat/", "world/sabers/", "world/minds/"],
        "move_ja": ["motion/", "walk"],
        "world_kotor": ["script/", "module", "world/scripts/"],
        "shared": ["lib", "world"]
    }
}"#;

/// The files of the made-up crate. A case replaces one of them.
const MADE_UP_FILES: [&str; 13] = [
    "lib.rs",
    "world.rs",
    "world/sabers.rs",
    "world/scripts.rs",
    "world/scripts/apply.rs",
    "world/minds.rs",
    "world/minds/choices.rs",
    "combat/mod.rs",
    "combat/bar_probes.rs",
    "motion/mod.rs",
    "walk.rs",
    "script/mod.rs",
    "module.rs",
];

/// The counter finds the other areas a file refers to by each rule of
/// `sim_areas`, and refuses a file without an area and a `super` above the
/// crate root.
#[test]
fn sim_area_counter() {
    // Each case is a file, its text, and either the other areas it refers
    // to with whether it has a glob import, or a part of the error.
    type Expected = Result<(&'static [&'static str], bool), &'static str>;
    let cases: [(&str, &str, Expected); 20] = [
        (
            "walk.rs",
            "use crate::combat::Sheet;",
            Ok((&["combat"], false)),
        ),
        (
            "walk.rs",
            "fn f() { crate::script::Menu::open(); }",
            Ok((&["world_kotor"], false)),
        ),
        (
            "walk.rs",
            "use crate::world::sabers;",
            Ok((&["combat"], false)),
        ),
        (
            "world/scripts/apply.rs",
            "use super::Seat;",
            Ok((&[], false)),
        ),
        (
            "world/scripts/apply.rs",
            "use super::super::sabers::Blade;",
            Ok((&["combat"], false)),
        ),
        (
            "world/minds/choices.rs",
            "use super::Mind;",
            Ok((&[], false)),
        ),
        ("world/minds/choices.rs", "use super::*;", Ok((&[], true))),
        (
            "walk.rs",
            "use crate::{Command, Snapshot};",
            Ok((&["shared"], false)),
        ),
        (
            "walk.rs",
            "use crate::{\n    combat::Sheet,\n    script::Menu as Talk,\n};",
            Ok((&["combat", "world_kotor"], false)),
        ),
        (
            "motion/mod.rs",
            "use crate::world::{sabers::{Blade, Hilt}, scripts, self};",
            Ok((&["combat", "shared", "world_kotor"], false)),
        ),
        (
            "walk.rs",
            "#[cfg(feature = \"probes\")]\n#[allow(dead_code)]\nfn probe() {\n    if true { crate::script::x(); }\n    crate::module::y();\n}\nuse crate::combat::Sheet;",
            Ok((&["combat"], false)),
        ),
        (
            "walk.rs",
            "#[cfg(feature = \"probes\")]\nuse crate::script::Menu;",
            Ok((&[], false)),
        ),
        (
            "walk.rs",
            "struct A {\n    #[cfg(feature = \"probes\")]\n    pub moves: Map<u32, crate::script::Moved>,\n    pub sheet: crate::combat::Sheet,\n}",
            Ok((&["combat"], false)),
        ),
        (
            "walk.rs",
            "#[cfg(feature = \"probes\")]\nfn p() { let s = \"}\"; let c = '{'; crate::script::x(); }\nfn q<'a>(m: &'a crate::module::Module) {}",
            Ok((&["world_kotor"], false)),
        ),
        (
            "walk.rs",
            "// use crate::script::Menu;\n/// See [`crate::combat::Sheet`].\n/* crate::module */\nlet s = \"crate::script::Menu\";",
            Ok((&[], false)),
        ),
        (
            "world/sabers.rs",
            "pub mod limits {\n    use super::super::scripts::Seat;\n}\nuse super::Clock;",
            Ok((&["shared", "world_kotor"], false)),
        ),
        (
            "walk.rs",
            "pub(in crate::script) fn f() {}",
            Ok((&[], false)),
        ),
        (
            "walk.rs",
            "use crate::combat::bar_probes::Bar;",
            Ok((&[], false)),
        ),
        (
            "module.rs",
            "use super::super::x;",
            Err("module.rs:1: the path super::super::x goes above the crate root"),
        ),
        ("fog.rs", "", Err("fog.rs has no area")),
    ];
    let areas = Areas::parse(MADE_UP_AREAS).expect("the made-up table is valid");
    for (file, source, expected) in cases {
        let files: Vec<(String, String)> = MADE_UP_FILES
            .iter()
            .filter(|&&other| other != file)
            .map(|other| (other.to_string(), String::new()))
            .chain([(file.to_string(), source.to_string())])
            .collect();
        let found = sim_areas::census(&areas, &files).map(|census| {
            let refers: Vec<String> = census.refers[file].keys().cloned().collect();
            (refers, census.globs.contains(file))
        });
        match (found, expected) {
            (Ok((refers, glob)), Ok((want, want_glob))) => {
                assert_eq!(
                    (refers, glob),
                    (want.iter().map(|s| s.to_string()).collect(), want_glob),
                    "{file}: {source}"
                );
            }
            (Err(problems), Err(part)) => {
                assert!(
                    problems.iter().any(|problem| problem.contains(part)),
                    "{file}: {problems:?}"
                );
            }
            (found, _) => panic!("{file}: {source}\nfound {found:?}, expected {expected:?}"),
        }
    }
}
