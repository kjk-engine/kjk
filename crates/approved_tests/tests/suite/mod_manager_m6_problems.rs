//! Tests for milestone M6 of the mod manager: the Problems panel of kjk Studio
//! shows what `kjk mod check` and the profile of test play say about the open
//! project, and it goes to the place of a problem.

use studio_core::editor::Target;
use studio_core::places::Place;

use crate::mod_manager_m1::{Temp, write_files};
use crate::mod_manager_m5_models::mod_toml;
use crate::mod_manager_m6_studio::open;

const AREA: &str = "schema_version = 1\nmodule = \"first\"\n
[[box]]\nname = \"my-mod.wall\"\ncentre = [0.0, 0.0, 0.0]\nsize = [1.0, 1.0, 1.0]\nyaw = 0.0\n
[[box]]\nname = \"my-mod.wall-2\"\ncentre = [5.0, 0.0, 0.0]\nsize = [1.0, 1.0, 1.0]\nyaw = 0.0\n";

#[test]
fn a_problem_names_its_place() {
    let temp = Temp::new("m6-places");
    let folder = temp.0.join("a folder/my-mod");
    let toml = mod_toml("my-mod", vfs::Game::Kotor1);
    write_files(
        &folder,
        &[
            ("mod.toml", toml.as_bytes()),
            ("areas/first.toml", AREA.as_bytes()),
            ("areas/tar_m02aa.toml", b"schema_version = 1\n"),
            ("override/k_open.nss", b"void main() {}\n"),
            ("records/items.rec.toml", b"\n"),
        ],
    );
    let project = open(&folder).expect("opens the mod");
    assert_eq!(project.module, "first");
    let file = |name: &str, line| Some(Place::File(folder.join(name), line));
    let script = |line| Some(Place::Script("k_open".into(), line));
    let whole = folder.join("records/items.rec.toml:12:3");
    let whole = format!("{}: the field cost is no number.", whole.display());
    for (text, want) in [
        (
            "my-mod/areas/first.toml: the box \"my-mod.wall-2\": it has no size.",
            Some(Place::Thing(Target::Box(1))),
        ),
        (
            "areas/first.toml: TOML parse error at line 9, column 1",
            file("areas/first.toml", Some(9)),
        ),
        (
            "areas/tar_m02aa.toml: the box \"my-mod.wall\": it has no size.",
            file("areas/tar_m02aa.toml", None),
        ),
        ("k_open.nss:3: a `;` is missing", script(Some(3))),
        (
            "The script `override/k_open.nss` has no main.",
            script(None),
        ),
        (whole.as_str(), file("records/items.rec.toml", Some(12))),
        ("another/mod.txt: a file that the mod lacks", None),
        ("../my-mod/mod.toml: outside", None),
        ("The mod has no description.", None),
    ] {
        assert_eq!(Place::of(&project, text), want, "{text}");
    }
}

#[cfg(unix)]
#[test]
fn studio_shows_what_kjk_says_about_the_mod() {
    use crate::mod_manager_m1::{add, kjk};
    use crate::mod_manager_m6_agent::{Program, call};
    use crate::mod_manager_m6_pipe::{CLAUDE, soon};
    use serde_json::{Value, json};
    use std::time::{Duration, Instant};

    let kjk = kjk("m6-problems");
    let program = Program::new(&kjk);
    let warning = "demo/areas/course.toml: the box \"demo.box-1\": it floats.";
    let check = |warnings: &[&str]| {
        let answer = json!({ "ok": true, "untrusted_metadata": { "warnings": warnings } });
        program.answers("check", &answer.to_string());
    };
    check(&["At the start."]);
    let mut studio = program.start(&kjk, &["tsl", "course", "--project", "demo"], &[]);
    let mut claude = studio.connect(CLAUDE);
    let mut run = |lines: &[&str]| {
        let answer = call(&mut claude, "studio_run", json!({ "lines": lines }));
        assert_eq!(answer["ok"], true, "{answer}");
        answer
    };
    let mut asks = studio.connect("Codex");
    let mut says = |want: &[&str]| {
        let mut last = Value::Null;
        let end = Instant::now() + Duration::from_secs(30);
        while last != json!(want) {
            assert!(Instant::now() < end, "{want:?} is not {last}");
            std::thread::sleep(Duration::from_millis(50));
            let status = call(&mut asks, "studio_status", json!({}));
            last = status["untrusted_metadata"]["problems"].clone();
        }
    };
    // kjk looks at the files when the project opens and after each save.
    says(&["Files: At the start."]);
    check(&[warning]);
    run(&["add box 1 2 0.5 2 2 1", "add box 5 2 0.5 1 1 1", "save"]);
    says(&[&format!("Files: {warning}")]);
    let folder = studio.projects.join("demo");
    let command = format!("mod check --json {}", folder.display());
    assert_eq!(program.runs("check"), [command.as_str(); 2]);

    // A click on a problem selects the thing that it is about.
    run(&["select box 1", "ui problem 1"]);
    soon("the selection", || {
        let answer = run(&["ui problems on"]);
        (answer["selected"]["target"] == "box 0").then_some(())
    });

    check(&[]);
    run(&["nudge 0 0 1", "save"]);
    says(&[]);
    assert_eq!(program.runs("check"), [command.as_str(); 3]);

    // The profile that has the project says what is wrong with it.
    let issue = |of: &str, title: &str| -> Value {
        json!({ "severity": "problem", "title": title, "body": "It does not load.", "mods": [of] })
    };
    let issues = [issue("demo", "It needs alpha."), issue("other", "No.")];
    program.answers(
        "issues",
        &json!({ "ok": true, "items": issues }).to_string(),
    );
    kjk.run(vec![add(&folder)]);
    run(&["play profile default-tsl"]);
    says(&["Test play: It needs alpha. It does not load."]);
    assert_eq!(
        program.runs("issues"),
        ["mod issues --json --profile default-tsl"]
    );
}

/// A script with a mistake does not keep the mod closed. Studio shows the level
/// without the mod's own files, and the panel names the script.
#[cfg(unix)]
#[test]
fn a_script_with_a_mistake_does_not_keep_the_mod_closed() {
    use crate::mod_manager_m1::kjk;
    use crate::mod_manager_m6_agent::{Program, call};
    use crate::mod_manager_m6_pipe::CLAUDE;
    use serde_json::json;

    let kjk = kjk("m6-mistake");
    crate::mod_manager_m5_find::game(&kjk);
    let folder = kjk.paths().projects.join("my-mod");
    let area = AREA.replace("\"first\"", "\"syn_m01aa\"");
    let toml =
        mod_toml("my-mod", vfs::Game::Kotor1).replace("\"0.1\"", "\"0.4\"") + "areas = true\n";
    write_files(
        &folder,
        &[
            ("mod.toml", toml.as_bytes()),
            ("areas/syn_m01aa.toml", area.as_bytes()),
            ("override/k_open.nss", b"void main()\n{\n    int n = 0\n}\n"),
        ],
    );
    let program = Program::new(&kjk);
    program.answers("check", "{ \"ok\": true }");
    let game = kjk.temp.0.join("game");
    let mut studio = program.start(
        &kjk,
        &[folder.to_str().expect("a path")],
        &[(vfs::Game::Kotor1.env_var(), &game)],
    );
    let mut claude = studio.connect(CLAUDE);
    let status = call(&mut claude, "studio_status", json!({}));
    assert_eq!(status["project"]["level"], "syn_m01aa", "{status}");
    let problems = &status["untrusted_metadata"]["problems"];
    let named = problems[0].as_str().expect("a problem");
    assert!(named.contains("k_open.nss line 4"), "{named}");
    assert!(named.contains("until this is corrected"), "{named}");
}
