//! The commands in `docs/EXPERIMENTS.md` name programs, tests and verbs that exist.

use std::fs;
use std::path::{Path, PathBuf};

/// The design leaves E22 for later.
const LATER: u32 = 22;
const LAST: u32 = 23;
const NO_COMMAND: &str = "There is no command yet.";

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn read(path: &str) -> String {
    let path = root().join(path);
    fs::read_to_string(&path).unwrap_or_else(|why| panic!("{}: {why}", path.display()))
}

/// The word after `name` in `words`.
fn after<'a>(words: &[&'a str], name: &str) -> Option<&'a str> {
    let at = words.iter().position(|word| *word == name)?;
    words.get(at + 1).copied()
}

/// `bad_link` or `snapshot-time` as the name of a variant.
fn variant(word: &str) -> String {
    let parts = word.split(['-', '_']);
    let parts = parts.map(|part| part[..1].to_uppercase() + &part[1..]);
    parts.collect()
}

/// All sources of the test target `target` in one text.
fn sources_of_test(target: &str) -> String {
    let folder = root().join("crates/approved_tests/tests").join(target);
    let files = fs::read_dir(&folder).unwrap_or_else(|why| panic!("{}: {why}", folder.display()));
    let files = files.map(|file| file.expect("a file").path());
    let files = files.filter(|file| file.is_file());
    files
        .map(|file| fs::read_to_string(file).expect("a source"))
        .collect()
}

/// Whether a command of the list names something that exists. There is no answer when a word is
/// missing.
fn exists(command: &str) -> Option<bool> {
    let words: Vec<&str> = command.split_whitespace().collect();
    let cargo = words.iter().position(|word| *word == "cargo");
    let (package, example) = (after(&words, "-p"), after(&words, "--example"));
    let is_there = match (cargo.map(|at| words[at + 1]), words[0]) {
        (Some("run"), _) => {
            let crate_folder = root().join("crates").join(package?);
            let file = match example {
                Some(example) => crate_folder.join("examples").join(format!("{example}.rs")),
                None => crate_folder.join("src/main.rs"),
            };
            file.is_file()
        }
        (Some("test"), _) => {
            let sources = sources_of_test(after(&words, "--test")?);
            let at = words.iter().position(|word| *word == "--nocapture")?;
            let names = &words[at + 1..];
            !names.is_empty()
                && names
                    .iter()
                    .all(|name| sources.contains(&format!("fn {name}(")))
        }
        // The name of a group of probes can have spaces, so it is in quotation marks.
        (None, "kjk") if words[1..3] == ["sim", "probes"] => {
            let (_, group) = command.split_once("--only \"")?;
            let (group, _) = group.split_once('"')?;
            read("crates/kjk/src/sim_probes.rs").contains(&format!("\n    (\"{group}\", "))
        }
        (None, "kjk") => {
            let (list, verb) = match words[1] {
                "net" => ("pub(crate) enum NetVerb {", words[2]),
                verb => ("enum Verb {", verb),
            };
            let verbs = read("crates/kjk/src/verbs.rs");
            let (_, verbs) = verbs.split_once(list)?;
            let name = variant(verb);
            let has_verb = [" {", "(", ","].map(|end| verbs.contains(&format!("    {name}{end}")));
            let (file, choices) = match verb {
                "space-pictures" => ("space_pictures.rs", "pub enum Which {"),
                _ => ("net_verbs.rs", "pub(crate) enum Experiment {"),
            };
            let experiments = read(&format!("crates/kjk/src/{file}"));
            let (_, experiments) = experiments.split_once(choices)?;
            let (experiments, _) = experiments.split_once("\n}")?;
            let has_experiment = |only| experiments.contains(&format!("    {},", variant(only)));
            has_verb.contains(&true) && after(&words, "--only").is_none_or(has_experiment)
        }
        _ => false,
    };
    Some(is_there)
}

#[test]
fn every_experiment_has_a_rule_and_a_command_that_exists() {
    let list = read("docs/EXPERIMENTS.md");
    let entries: Vec<&str> = list.split("\n## E").skip(1).collect();
    let numbers: Vec<u32> = entries
        .iter()
        .map(|entry| {
            let number = entry.split_whitespace().next().expect("a number");
            number.parse().expect("the number of an experiment")
        })
        .collect();
    let right: Vec<u32> = (1..=LAST).filter(|number| *number != LATER).collect();
    assert_eq!(numbers, right);
    for (number, entry) in numbers.iter().zip(&entries) {
        assert!(entry.contains("\n- Pass rule: "), "E{number} has no rule");
        let blocks = entry.split("```sh\n").skip(1);
        let blocks = blocks.map(|block| block.split("```").next().expect("the end of a block"));
        let commands: Vec<&str> = blocks.flat_map(str::lines).collect();
        assert_eq!(
            commands.is_empty(),
            entry.contains(NO_COMMAND),
            "E{number} needs a command, or has to say that there is none"
        );
        for command in commands {
            assert_eq!(exists(command), Some(true), "E{number}: {command}");
        }
    }
}
