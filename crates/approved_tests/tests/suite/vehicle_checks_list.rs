//! The checks of vehicles and space (`vehicle_probes`) are in two lists. `kjk sim probes` has one,
//! and it needs the whole game. The example `vehicles` has the other one, and CI runs it. A group
//! that is missing in the second list runs nowhere without somebody noticing it.

use std::collections::BTreeSet;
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

/// Every function of `vehicle_probes` that `code` names, such as `on_foot::probes`.
fn functions(code: &str) -> BTreeSet<&str> {
    let named = code.split("vehicle_probes::").skip(1);
    named
        .map(|rest| {
            let is_path = |letter: char| letter.is_alphanumeric() || "_:".contains(letter);
            let end = rest.find(|letter| !is_path(letter));
            &rest[..end.unwrap_or(rest.len())]
        })
        .collect()
}

#[test]
fn ci_runs_every_group_of_the_vehicle_checks() {
    let game = code("crates/kjk/src/sim_probes.rs");
    let list = game.split("const GROUPS: &[Group] = &[").nth(1);
    let list = list.and_then(|rest| rest.split("\n];").next());
    let of_game = functions(list.expect("the list of kjk"));
    assert!(of_game.contains("ships"), "{of_game:?}");

    let program = code("crates/vehicle_probes/examples/vehicles.rs");
    let of_program = functions(&program);
    let missing: Vec<_> = of_game.difference(&of_program).collect();
    assert!(missing.is_empty(), "the example has no {missing:?}");

    let ci = root().join(".github/workflows/ci.yml");
    let ci = fs::read_to_string(ci).expect("the workflow of CI");
    // Behind the name of the example would be the only groups that run.
    let runs = |line: &str| line.ends_with("-p vehicle_probes --example vehicles");
    assert!(ci.lines().any(runs));
}

#[test]
fn every_module_with_vehicle_checks_is_run() {
    let folder = "crates/vehicle_probes";
    let files = |part: &str| {
        let found = fs::read_dir(root().join(folder).join(part)).expect("the folder");
        let names = found.map(|file| file.expect("a file").file_name());
        let names = names.map(|name| name.into_string().expect("a name"));
        let names = names.filter(|name| name.ends_with(".rs"));
        names
            .map(|name| (code(&format!("{folder}/{part}/{name}")), name))
            .collect::<Vec<_>>()
    };
    let sources = files("src");
    let all = [sources.clone(), files("examples")].concat();
    let mut modules = 0;
    for (own, name) in &sources {
        if !own.contains("pub fn probes(") {
            continue;
        }
        modules += 1;
        let call = format!("{}::probes", name.trim_end_matches(".rs"));
        let is_run = (all.iter()).any(|(code, other)| other != name && code.contains(&call));
        assert!(is_run, "nothing in {folder} runs `{call}`");
    }
    assert!(modules > 0);
}
