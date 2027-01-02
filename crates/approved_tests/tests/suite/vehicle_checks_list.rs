//! The checks of vehicles and space are in one list, `vehicle_probes::groups::GROUPS`. CI runs all
//! of them with the program `vehicles`. A module that is missing in the list runs nowhere without
//! somebody noticing it.

use std::fs;
use std::path::{Path, PathBuf};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The file `name` of the repository, without the comments.
fn code(name: &str) -> String {
    let text = fs::read_to_string(root().join(name)).unwrap_or_else(|why| panic!("{name}: {why}"));
    let lines = text.lines().map(|line| line.split("//").next());
    lines.flatten().collect::<Vec<_>>().join("\n")
}

#[test]
fn ci_runs_every_group_of_the_vehicle_checks() {
    let program = code("crates/vehicle_probes/examples/vehicles.rs");
    assert!(program.contains("vehicle_probes::groups::{GROUPS"));
    let ci = root().join(".github/workflows/ci.yml");
    let ci = fs::read_to_string(ci).expect("the workflow of CI");
    // Behind the name of the program would be the only groups that run.
    let runs = |line: &str| line.ends_with("run: target/ci-test/examples/vehicles");
    assert!(ci.lines().any(runs));
}

#[test]
fn every_module_with_vehicle_checks_is_run() {
    // The code of each file, with its path. A program can have the same file name as a module.
    let files = |folder: &str| {
        let found = fs::read_dir(root().join(folder)).expect("the folder");
        let names = found.map(|file| file.expect("a file").file_name());
        let names = names.map(|name| name.into_string().expect("a name"));
        let names = names.filter(|name| name.ends_with(".rs"));
        names
            .map(|name| format!("{folder}/{name}"))
            .map(|path| (code(&path), path))
            .collect::<Vec<_>>()
    };
    let folder = "crates/vehicle_probes/src/";
    let sources = files(folder.trim_end_matches('/'));
    let all = [sources.clone(), files("crates/vehicle_probes/examples")].concat();
    let mut modules = 0;
    for (own, path) in &sources {
        if !own.contains("pub fn probes(") {
            continue;
        }
        modules += 1;
        let name = path.trim_start_matches(folder).trim_end_matches(".rs");
        let call = format!("{name}::probes");
        let is_run = (all.iter()).any(|(code, other)| other != path && code.contains(&call));
        assert!(is_run, "nothing runs `{call}`");
    }
    assert!(modules > 0);
}
