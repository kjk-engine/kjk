//! `replay_corpus_*`: the logic of `cargo xtask replay-corpus` that needs
//! neither `kjk` nor the games' data (`replay_corpus`, docs/EQUIVALENCE.md).

use std::collections::BTreeSet;
use std::path::Path;

use replay_corpus::{
    compare, costs, entries, merged, named_runs, only_names, planned, replay_vars, run_pid,
    unstable_key, verdict,
};
use serde_json::{Value, json};

fn names(list: &[&str]) -> BTreeSet<String> {
    list.iter().map(|name| (*name).to_string()).collect()
}

fn corpus() -> Value {
    json!({"entries": [
        {"name": "a", "args": ["sim", "record"]},
        {"name": "b", "args": ["chain", "k1"], "replay_env": {"KJK_REPLAY_STAGE": "arena"},
         "known_unstable": {"r/inputs.kjkr": "why"}},
    ]})
}

fn manifest() -> Value {
    json!({"commit": "c1", "entries": [
        {"name": "a", "recordings": [{"file": "x.kjkr", "end": "e1"}]},
        {"name": "b", "replay_env": {"KJK_REPLAY_STAGE": "arena"},
         "recordings": [{"file": "r/1.kjkr", "end": "e2"}, {"file": "r/2.kjkr", "end": "e3"}]},
        {"name": "empty", "recordings": []},
    ]})
}

#[test]
fn replay_corpus_only_names() {
    approved_tests::init_stage_plugins();
    let cases: [(&str, Option<&[&str]>); 4] = [
        ("a,b", Some(&["a", "b"])),
        (" a , ,b ", Some(&["a", "b"])),
        ("", None),
        (" , ", None),
    ];
    for (text, want) in cases {
        assert_eq!(only_names(text).ok(), want.map(names), "--only {text:?}");
    }
}

#[test]
fn replay_corpus_entries() {
    approved_tests::init_stage_plugins();
    let all = entries(&corpus(), None).expect("the corpus reads");
    assert_eq!(all.len(), 2);
    assert_eq!(all[1].replay_env["KJK_REPLAY_STAGE"], "arena");
    assert_eq!(all[1].known_unstable["r/inputs.kjkr"], "why");
    let chosen = entries(&corpus(), Some(&names(&["b"]))).expect("b is an entry");
    assert_eq!(
        chosen.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(),
        ["b"]
    );
    let refused: [(&str, Value, Option<&[&str]>); 5] = [
        ("an unknown --only name", corpus(), Some(&["a", "typo"])),
        ("no list", json!({}), None),
        ("an empty list", json!({"entries": []}), None),
        (
            "an entry without args",
            json!({"entries": [{"name": "a"}]}),
            None,
        ),
        (
            "two entries of one name",
            json!({"entries": [{"name": "a", "args": ["x"]}, {"name": "a", "args": ["y"]}]}),
            None,
        ),
    ];
    for (what, corpus, only) in refused {
        assert!(
            entries(&corpus, only.map(names).as_ref()).is_err(),
            "{what} is refused"
        );
    }
}

/// The repository's own list reads, and every entry says why it is there.
#[test]
fn replay_corpus_list_reads() {
    approved_tests::init_stage_plugins();
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/replay-corpus/corpus.json");
    let text = std::fs::read_to_string(&path).expect("corpus.json reads");
    let corpus: Value = serde_json::from_str(&text).expect("corpus.json is JSON");
    let all = entries(&corpus, None).expect("corpus.json is a valid list");
    assert!(!all.is_empty());
    for entry in corpus["entries"].as_array().expect("a list") {
        assert!(
            entry["why"].as_str().is_some_and(|why| !why.is_empty()),
            "{} says why it is there",
            entry["name"]
        );
    }
}

#[test]
fn replay_corpus_planned() {
    approved_tests::init_stage_plugins();
    let all = planned(&manifest(), None).expect("three recordings");
    assert_eq!(
        all.iter()
            .map(|p| (p.entry.as_str(), p.file.as_str(), p.end.as_str()))
            .collect::<Vec<_>>(),
        [
            ("a", "x.kjkr", "e1"),
            ("b", "r/1.kjkr", "e2"),
            ("b", "r/2.kjkr", "e3")
        ]
    );
    assert_eq!(all[1].replay_env["KJK_REPLAY_STAGE"], "arena");
    assert!(all[0].replay_env.is_empty());
    assert_eq!(
        planned(&manifest(), Some(&names(&["b"]))).expect("b").len(),
        2
    );
    // A check that would replay nothing fails instead of passing.
    let refused: [(&str, Value, Option<&[&str]>); 5] = [
        ("an unknown --only name", manifest(), Some(&["typo"])),
        ("an entry without recordings", manifest(), Some(&["empty"])),
        ("an empty manifest", json!({"entries": []}), None),
        ("no entries list", json!({}), None),
        (
            "a recording without an end hash",
            json!({"entries": [{"name": "a", "recordings": [{"file": "x.kjkr"}]}]}),
            None,
        ),
    ];
    for (what, manifest, only) in refused {
        assert!(
            planned(&manifest, only.map(names).as_ref()).is_err(),
            "{what} is refused"
        );
    }
}

#[test]
fn replay_corpus_verdict() {
    approved_tests::init_stage_plugins();
    let diverged = ["a/x.kjkr".to_string()];
    let cases: [(usize, &[String], bool); 4] = [
        (3, &[], true),
        (0, &[], false),
        (3, &diverged, false),
        (0, &diverged, false),
    ];
    for (same, diverged, passes) in cases {
        assert_eq!(
            verdict(same, diverged).is_ok(),
            passes,
            "{same} same, {diverged:?}"
        );
    }
}

#[test]
fn replay_corpus_merged() {
    approved_tests::init_stage_plugins();
    let fresh = vec![
        json!({"name": "b", "recordings": []}),
        json!({"name": "new", "recordings": []}),
    ];
    let entries = merged(&manifest(), "c1", fresh.clone()).expect("the same commit");
    let order: Vec<&str> = entries
        .iter()
        .map(|e| e["name"].as_str().unwrap_or(""))
        .collect();
    assert_eq!(order, ["a", "b", "empty", "new"]);
    assert_eq!(entries[0], manifest()["entries"][0], "a is kept as it was");
    assert_eq!(entries[1], fresh[0], "b is the new one");
    assert!(
        merged(&manifest(), "c2", fresh).is_err(),
        "another commit is refused"
    );
}

#[test]
fn replay_corpus_run_folders() {
    approved_tests::init_stage_plugins();
    let vars = [
        "KJK_REPLAY_STAGE",
        "PATH",
        "KJK_REPLAY_TIMES",
        "KJK_SETTINGS",
    ];
    assert_eq!(
        replay_vars(vars.iter().map(|name| (*name).to_string())),
        ["KJK_REPLAY_STAGE", "KJK_REPLAY_TIMES"]
    );
    let pids: [(&str, Option<u32>); 3] = [
        ("20261204-233920-66569", Some(66569)),
        ("20261204-233920", Some(233920)),
        ("folder", None),
    ];
    for (name, pid) in pids {
        assert_eq!(run_pid(name), pid, "{name}");
    }
    let log = "goal 1\ntranscript and recording: kjk-artifacts/runs/20261204-1-7\n\
               transcript and recording: C:\\kjk\\runs\\20261204-2-8\\\nfacts: x";
    assert_eq!(named_runs(log), ["20261204-1-7", "20261204-2-8"]);
    let keys: [(Option<&str>, &str, &str); 2] = [
        (
            Some("prologue"),
            "20261204-1-7/inputs.kjkr",
            "prologue/inputs.kjkr",
        ),
        (None, "20261204-1-7/blocks.kjkr", "20261204-1-7/blocks.kjkr"),
    ];
    for (route, path, key) in keys {
        assert_eq!(unstable_key(route, path), key);
    }
}

#[test]
fn replay_corpus_step_times() {
    approved_tests::init_stage_plugins();
    let facts = json!({"costs": [
        {"entities": 40, "hz": 125, "mean_us": 50.0, "p99_us": 80.0, "max_us": 400.0},
        {"entities": 160, "hz": 125, "mean_us": 70.0, "p99_us": 90.0, "max_us": 300.0},
    ]});
    let now = costs(&facts).expect("two cells");
    assert_eq!(now.len(), 2);
    assert!(costs(&json!({"costs": []})).is_err(), "no cells");
    assert!(
        costs(&json!({"costs": [{"entities": 40}]})).is_err(),
        "a cell without times"
    );
    let base = json!({"costs": [
        {"entities": 40, "hz": 125, "mean_us": 40.0, "p99_us": 80.0, "max_us": 400.0},
    ]});
    let lines = compare(&base, &now);
    assert_eq!(lines.len(), 3, "a header and a line a cell");
    assert!(
        lines[1].contains("40.0/50.0") && lines[1].ends_with("+25.0%"),
        "{}",
        lines[1]
    );
    assert!(
        lines[2].contains("-/70.0") && lines[2].ends_with('-'),
        "{}",
        lines[2]
    );
    // A manifest of the first format kept the printed lines.
    let old = json!(["tick rates", "  40 125 49.0"]);
    let lines = compare(&old, &now);
    assert!(lines.iter().any(|line| line.contains("40 125 49.0")));
    assert!(
        lines
            .iter()
            .any(|line| line.contains("160 entities at 125 Hz: mean 70.0"))
    );
}
