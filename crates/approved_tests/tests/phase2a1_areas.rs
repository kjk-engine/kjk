//! The areas of the sim (`docs/SIM.md`, section "Areas"). The first test
//! counts the references between the areas of `crates/sim/src` and compares
//! them with `data/sim-area-edges.json`. The other tests run the counter,
//! the table of areas and the comparison with the pins on a small made-up
//! crate.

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
    approved_tests::init_stage_plugins();
    let areas = Areas::parse(&read(AREAS_FILE)).expect("the table of areas is valid");
    let names = areas.names();
    let source = approved_tests::workspace().join(SIM_SOURCE);
    let files = sim_areas::read_tree(&source, |path| areas.is_probe_file(path))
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

/// The files of the made-up crate and their texts. A case replaces one of
/// them.
const MADE_UP_FILES: [(&str, &str); 13] = [
    (
        "lib.rs",
        "pub struct Command;\npub use world::Snapshot;\npub use world::sabers;\npub use script::Menu as Talk;",
    ),
    ("world.rs", "pub use sabers::Blade;"),
    ("world/sabers.rs", ""),
    ("world/scripts.rs", ""),
    ("world/scripts/apply.rs", ""),
    ("world/minds.rs", ""),
    ("world/minds/choices.rs", ""),
    ("combat/mod.rs", ""),
    ("combat/bar_probes.rs", ""),
    ("motion/mod.rs", ""),
    ("walk.rs", ""),
    ("script/mod.rs", ""),
    ("module.rs", ""),
];

/// The made-up crate with `file` replaced by `source`, or with `file` left
/// out when `source` is `None`.
fn made_up_crate(file: &str, source: Option<&str>) -> Vec<(String, String)> {
    MADE_UP_FILES
        .iter()
        .filter(|(other, _)| *other != file)
        .map(|(other, text)| (other.to_string(), text.to_string()))
        .chain(source.map(|source| (file.to_string(), source.to_string())))
        .collect()
}

fn made_up_areas() -> Areas {
    Areas::parse(MADE_UP_AREAS).expect("the made-up table is valid")
}

/// The counter finds the other areas a file refers to by each rule of
/// `sim_areas`, finds glob imports of the crate's modules, and refuses a
/// file without an area, a file that does not parse, a probe mark it cannot
/// remove, a `super` above the crate root, a name the crate root does not
/// have, and a loop of imports.
#[test]
fn sim_area_counter() {
    approved_tests::init_stage_plugins();
    // Each case is a file, its text, and either the other areas it refers
    // to with whether it has a glob import, or a part of the error.
    type Expected = Result<(&'static [&'static str], bool), &'static str>;
    const PROBES: &str = "#[cfg(feature = \"probes\")]";
    let cases: Vec<(&str, String, Expected)> = vec![
        ("walk.rs", "use crate::combat::Sheet;".into(), Ok((&["combat"], false))),
        ("walk.rs", "fn f() { crate::script::Menu::open(); }".into(), Ok((&["world_kotor"], false))),
        ("walk.rs", "use crate::world::sabers;".into(), Ok((&["combat"], false))),
        ("world/scripts/apply.rs", "use super::Seat;".into(), Ok((&[], false))),
        ("world/scripts/apply.rs", "use super::super::sabers::Blade;".into(), Ok((&["combat"], false))),
        ("world/minds/choices.rs", "use super::Mind;".into(), Ok((&[], false))),
        ("walk.rs", "use crate::{Command, Snapshot};".into(), Ok((&["shared"], false))),
        (
            "walk.rs",
            "use crate::{\n    combat::Sheet,\n    script::Menu as Talk,\n};".into(),
            Ok((&["combat", "world_kotor"], false)),
        ),
        (
            "motion/mod.rs",
            "use crate::world::{sabers::{Blade, Hilt}, scripts, self};".into(),
            Ok((&["combat", "shared", "world_kotor"], false)),
        ),
        // A name that the crate root imports leads to the module it comes
        // from, and so does a name that another module imports.
        ("walk.rs", "use crate::sabers::Blade;".into(), Ok((&["combat", "shared"], false))),
        ("walk.rs", "use crate::Talk;".into(), Ok((&["shared", "world_kotor"], false))),
        ("walk.rs", "use crate::world::Blade;".into(), Ok((&["combat", "shared"], false))),
        ("walk.rs", "use crate::Nothing;".into(), Err("names Nothing, which the crate root")),
        (
            "lib.rs",
            "pub use self::Again as Round;\npub use self::Round as Again;\nfn f() { Round::x(); }".into(),
            Err("passes through more than 16 imports"),
        ),
        // A path in `self::`, a path that starts with a child module, a
        // path after a single colon and a path inside a macro count too.
        ("world.rs", "fn f() { self::sabers::swing(); }".into(), Ok((&["combat"], false))),
        ("world.rs", "fn f() { scripts::run(); }".into(), Ok((&["world_kotor"], false))),
        ("walk.rs", "fn f(x:crate::script::Menu) {}".into(), Ok((&["world_kotor"], false))),
        ("walk.rs", "fn f() { vec![crate::script::x()]; }".into(), Ok((&["world_kotor"], false))),
        // Every glob import of a module of the crate is found, and a glob
        // of an enum's variants or of another crate is not.
        ("world/minds/choices.rs", "use super::*;".into(), Ok((&[], true))),
        ("world/minds/choices.rs", "use super::super::*;".into(), Ok((&["shared"], true))),
        ("world/minds/choices.rs", "use crate::*;".into(), Ok((&["shared"], true))),
        ("world/minds/choices.rs", "use crate::world::*;".into(), Ok((&["shared"], true))),
        ("world/minds/choices.rs", "use super::{*};".into(), Ok((&[], true))),
        ("world/minds/choices.rs", "use  super ::\n *  ;".into(), Ok((&[], true))),
        ("world.rs", "pub(crate) use {sabers::*, scripts::Seat};".into(), Ok((&["combat", "world_kotor"], true))),
        ("world/minds/choices.rs", "use crate::script::Kind::*;".into(), Ok((&["world_kotor"], false))),
        ("world/minds/choices.rs", "use std::collections::*;".into(), Ok((&[], false))),
        // Items, statements, fields and match arms marked for the probes
        // are left out, whatever their shape.
        (
            "walk.rs",
            format!("{PROBES}\n#[allow(dead_code)]\nfn probe() {{\n    if true {{ crate::script::x(); }}\n    crate::module::y();\n}}\nuse crate::combat::Sheet;"),
            Ok((&["combat"], false)),
        ),
        ("walk.rs", format!("{PROBES}\nuse crate::script::Menu;"), Ok((&[], false))),
        (
            "walk.rs",
            format!("struct A {{\n    {PROBES}\n    pub moves: Map<u32, crate::script::Moved>,\n    pub sheet: crate::combat::Sheet,\n}}"),
            Ok((&["combat"], false)),
        ),
        (
            "walk.rs",
            format!("{PROBES}\nfn p() {{ let s = \"}}\"; let c = '{{'; crate::script::x(); }}\nfn q<'a>(m: &'a crate::module::Module) {{}}"),
            Ok((&["world_kotor"], false)),
        ),
        (
            "walk.rs",
            format!("{PROBES}\nfn f<T>(t: T) where T: Clone, T: Copy {{ crate::script::x(); }}\nuse crate::combat::Sheet;"),
            Ok((&["combat"], false)),
        ),
        (
            "walk.rs",
            format!("fn f() {{\n    {PROBES}\n    crate::script::tell(1);\n    let _ = 2;\n}}"),
            Ok((&[], false)),
        ),
        (
            "walk.rs",
            format!("fn f(x: u8) {{ match x {{ {PROBES} 1 => crate::script::x(), _ => {{}} }} }}"),
            Ok((&[], false)),
        ),
        ("walk.rs", format!("fn f<{PROBES} T>() {{}}"), Err("cannot remove the item marked")),
        // Comments, strings of every kind and `pub(in ..)` name nothing.
        (
            "walk.rs",
            "// use crate::script::Menu;\n/// See [`crate::combat::Sheet`].\n/* crate::module */\nfn f() { let s = \"crate::script::Menu\"; }".into(),
            Ok((&[], false)),
        ),
        (
            "walk.rs",
            "fn f() { let a = br#\"crate::script::x\"#; let b = cr#\"}\"#; let c = c\"{\"; }\nuse crate::combat::Sheet;".into(),
            Ok((&["combat"], false)),
        ),
        ("walk.rs", "pub(in crate::script) fn f() {}".into(), Ok((&[], false))),
        (
            "world/sabers.rs",
            "pub mod limits {\n    use super::super::scripts::Seat;\n}\nuse super::Clock;".into(),
            Ok((&["shared", "world_kotor"], false)),
        ),
        ("walk.rs", "use crate::combat::bar_probes::Bar;".into(), Ok((&[], false))),
        (
            "module.rs",
            "use super::super::x;".into(),
            Err("module.rs:1: the path super::super::x goes above the crate root"),
        ),
        ("walk.rs", "fn (".into(), Err("walk.rs:1: the file cannot be read as Rust")),
        ("fog.rs", String::new(), Err("fog.rs has no area")),
    ];
    let areas = made_up_areas();
    for (file, source, expected) in cases {
        let files = made_up_crate(file, Some(&source));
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

/// The table of areas refuses an entry that matches no file and a file
/// that two entries match.
#[test]
fn sim_area_table() {
    approved_tests::init_stage_plugins();
    let areas = made_up_areas();
    let without_walk = sim_areas::census(&areas, &made_up_crate("walk.rs", None));
    let problems = without_walk.expect_err("the entry walk matches no file");
    assert_eq!(
        problems,
        ["The entry walk of data/sim-areas.json matches no file."]
    );
    let twice = Areas::parse(
        &MADE_UP_AREAS.replace("\"world/scripts/\"]", "\"world/scripts/\", \"walk\"]"),
    )
    .expect("the changed table is valid");
    let problems = sim_areas::census(&twice, &made_up_crate("", None))
        .expect_err("walk.rs matches two entries");
    assert!(
        problems
            .iter()
            .any(|problem| problem.starts_with("walk.rs matches more than one entry")),
        "{problems:?}"
    );
}

/// The comparison with `data/sim-area-edges.json` passes on the right pins
/// and names each kind of wrong pin.
#[test]
fn sim_area_pins() {
    approved_tests::init_stage_plugins();
    let areas = made_up_areas();
    let names = areas.names();
    let mut files = made_up_crate("walk.rs", Some("use crate::combat::Sheet;"));
    files.retain(|(file, _)| file != "world/minds/choices.rs");
    files.push(("world/minds/choices.rs".into(), "use super::*;".into()));
    let census = sim_areas::census(&areas, &files).expect("the made-up crate counts");
    let right: serde_json::Value =
        serde_json::from_str(&census.pins_json(&names)).expect("the pins are JSON");
    assert_eq!(right["edges"]["move_ja -> combat"], 1);
    assert_eq!(
        right["glob_imports"],
        serde_json::json!(["world/minds/choices.rs"])
    );
    // Each case changes the right pins and names a part of the one problem
    // that the comparison then reports, or none.
    type Change = fn(&mut serde_json::Value);
    let cases: [(Change, Option<&str>); 7] = [
        (|_| {}, None),
        (
            |pins| pins["edges"]["move_ja -> combat"] = 0.into(),
            Some(
                "1 files of move_ja now refer to combat, more than the 0 that data/sim-area-edges.json allows. The files are: walk.rs (names combat).",
            ),
        ),
        (
            |pins| pins["edges"]["move_ja -> combat"] = 2.into(),
            Some("Only 1 files of move_ja now refer to combat, fewer than the 2"),
        ),
        (
            |pins| pins["edges"]["shared -> combat"] = 0.into(),
            Some("pins shared -> combat, which is not a pair of areas."),
        ),
        (
            |pins| {
                _ = pins["edges"]
                    .as_object_mut()
                    .unwrap()
                    .remove("combat -> move_ja")
            },
            Some("has no number for combat -> move_ja."),
        ),
        (
            |pins| pins["glob_imports"] = serde_json::json!([]),
            Some("world/minds/choices.rs has a glob import of a module of the crate"),
        ),
        (
            |pins| pins["glob_imports"] = serde_json::json!(["world/minds/choices.rs", "walk.rs"]),
            Some("walk.rs no longer has a glob import of a module of the crate."),
        ),
    ];
    for (change, part) in cases {
        let mut pins = right.clone();
        change(&mut pins);
        let problems = census.check(&names, &pins.to_string());
        match part {
            None => assert!(problems.is_empty(), "{problems:?}"),
            Some(part) => assert!(
                problems.len() == 1 && problems[0].contains(part),
                "{part}: {problems:?}"
            ),
        }
    }
    for (pins, part) in [
        ("not JSON", "is not JSON"),
        ("{}", "has no object named edges."),
    ] {
        let problems = census.check(&names, pins);
        assert!(
            problems.len() == 1 && problems[0].contains(part),
            "{problems:?}"
        );
    }
}
