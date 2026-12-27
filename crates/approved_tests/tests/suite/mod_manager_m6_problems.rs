//! Tests for milestone M6 of the mod manager: the Problems panel of kjk Studio
//! shows what `kjk mod check` and the profile of test play say about the open
//! project, and it goes to the place of a problem.

use studio_core::editor::Target;
use studio_core::places::Place;
#[cfg(unix)]
use vfs::profile::{LayerKind, Profile, ProfileLayer};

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
            ("override/K_SHUT.NSS", b"void main() {}\n"),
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
        (
            "override/K_SHUT.NSS: no main",
            Some(Place::Script("k_shut".into(), None)),
        ),
        (whole.as_str(), file("records/items.rec.toml", Some(12))),
        ("another/mod.txt: a file that the mod lacks", None),
        ("../my-mod/mod.toml: outside", None),
        ("The mod has no description.", None),
    ] {
        assert_eq!(Place::of(&project, text), want, "{text}");
    }
    // The message of a compiler does not always name the script.
    for (why, want) in [
        ("line 4: a `;` is missing", script(Some(4))),
        (
            "k_shut.nss:2: no value",
            Some(Place::Script("k_shut".into(), Some(2))),
        ),
        ("It has no main.", script(None)),
    ] {
        let place = Place::of_script(&project, "k_open", why);
        assert_eq!(Some(place), want, "{why}");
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

    // A profile can have another copy of the mod. Test play uses the files of
    // the project, so what kjk says about the copy does not count.
    let copy = kjk.temp.0.join("copy/demo");
    let toml = mod_toml("demo", vfs::Game::Kotor2);
    write_files(&copy, &[("mod.toml", toml.as_bytes())]);
    let mut profile = Profile::stock("copy", vfs::Game::Kotor2);
    profile.layers.push(ProfileLayer {
        name: "demo".to_string(),
        kind: LayerKind::ModFolder,
        path: Some(copy),
        namespace: None,
        enabled: true,
        hidden_files: Vec::new(),
    });
    let file = kjk.paths().root.join("profiles/copy.toml");
    std::fs::write(file, profile.to_toml()).expect("writes the profile");
    run(&["play profile copy"]);
    says(&[]);
    assert_eq!(program.runs("issues").len(), 1);
}

#[cfg(unix)]
mod with_a_game {
    use serde_json::{Value, json};

    use super::*;
    use crate::mod_manager_m1::{Kjk, kjk};
    use crate::mod_manager_m6_agent::{Program, Studio, call};
    use crate::mod_manager_m6_pipe::{CLAUDE, within};

    /// Opens a mod for a level of a made-up game in Studio. `needs` goes into
    /// its `mod.toml`, and `file` is one more file of the mod.
    fn open_mod(kjk: &Kjk, needs: &str, file: (&str, &str)) -> Studio {
        crate::mod_manager_m5_find::game(kjk);
        let folder = kjk.paths().projects.join("my-mod");
        let area = AREA.replace("\"first\"", "\"syn_m01aa\"");
        let toml = mod_toml("my-mod", vfs::Game::Kotor1).replace("\"0.1\"", "\"0.4\"")
            + "areas = true\n"
            + needs;
        write_files(
            &folder,
            &[
                ("mod.toml", toml.as_bytes()),
                ("areas/syn_m01aa.toml", area.as_bytes()),
                (file.0, file.1.as_bytes()),
            ],
        );
        let program = Program::new(kjk);
        program.answers("check", "{ \"ok\": true }");
        let game = kjk.temp.0.join("game");
        program.start(
            kjk,
            &[folder.to_str().expect("a path")],
            &[(vfs::Game::Kotor1.env_var(), &game)],
        )
    }

    /// The problems in the answer of `studio_status`.
    fn problems(status: &Value) -> Vec<&str> {
        let problems = &status["untrusted_metadata"]["problems"];
        let all = problems.as_array().expect("the problems");
        (all.iter())
            .map(|each| each.as_str().expect("a problem"))
            .collect()
    }

    /// The one problem in the answer of `studio_status`.
    fn one_problem(status: &Value) -> &str {
        let all = problems(status);
        assert_eq!(all.len(), 1, "{all:?}");
        all[0]
    }

    /// A script with a mistake does not keep the mod closed. Studio shows the
    /// level without the mod's own files, and the panel names the script.
    #[test]
    fn a_script_with_a_mistake_does_not_keep_the_mod_closed() {
        let kjk = kjk("m6-mistake");
        let script = ("override/k_open.nss", "void main()\n{\n    int n = 0\n}\n");
        let mut studio = open_mod(&kjk, "", script);
        let mut claude = studio.connect(CLAUDE);
        let status = call(&mut claude, "studio_status", json!({}));
        assert_eq!(status["project"]["level"], "syn_m01aa", "{status}");
        let named = problems(&status)[0];
        assert!(named.contains("k_open.nss line 4"), "{named}");
        assert!(named.contains("until this is fixed"), "{named}");
    }

    /// Studio opens a mod without a file that it cannot show, and the panel
    /// says so.
    #[test]
    fn a_file_that_studio_left_out_is_a_problem() {
        let kjk = kjk("m6-left-out");
        let mut studio = open_mod(&kjk, "", ("override/nowhere.git", ""));
        let mut claude = studio.connect(CLAUDE);
        let status = call(&mut claude, "studio_status", json!({}));
        assert_eq!(status["project"]["level"], "syn_m01aa", "{status}");
        let wanted = "Project: kjk Studio does not show override/nowhere.git, because it found no level with the area nowhere.";
        let all = problems(&status);
        assert!(all.contains(&wanted), "{all:?}");
    }

    /// The profile that the player chose for test play can be deleted or
    /// damaged later, and a mod that the project needs can be missing. Studio
    /// opens the project all the same, and the panel says what is wrong.
    #[test]
    fn a_missing_profile_or_mod_does_not_keep_the_mod_closed() {
        let chosen = |name: &str| {
            format!(
                "home_module = \"syn_m01aa\"\nhome_area = \"syn_area\"\n\
                 test_play = \"base_profile\"\nbase_profile = \"{name}\"\n"
            )
        };
        let (gone, broken) = (chosen("gone"), chosen("broken"));
        let project = ".kjk-studio/project.toml";
        for (name, needs, file, says) in [
            (
                "gone",
                "",
                (project, gone.as_str()),
                "The test-play profile \"gone\" does not exist.",
            ),
            ("broken", "", (project, broken.as_str()), "broken.toml"),
            (
                "needs",
                "\n[requires]\nmods = [\"not-here\"]\n",
                ("override/readme.txt", ""),
                "The project needs the mod not-here",
            ),
        ] {
            let kjk = kjk(&format!("m6-missing-{name}"));
            let broken = kjk.paths().root.join("profiles/broken.toml");
            std::fs::write(broken, "= broken").expect("writes a damaged profile");
            let mut studio = open_mod(&kjk, needs, file);
            let mut claude = studio.connect(CLAUDE);
            let mut status = || call(&mut claude, "studio_status", json!({}));
            let first = status();
            assert_eq!(first["project"]["level"], "syn_m01aa", "{first}");
            let problem = one_problem(&first);
            assert!(problem.starts_with("Test play: "), "{problem}");
            assert!(problem.contains(says), "{problem}");
            assert!(
                problem.contains("the mods of test play until this is fixed"),
                "{problem}"
            );
            if !needs.is_empty() {
                continue;
            }
            // Another choice corrects it.
            let lines = json!({ "lines": ["play profile --game"] });
            let answer = call(&mut claude, "studio_run", lines);
            assert_eq!(answer["ok"], true, "{answer}");
            within(60, "panel without problems", || {
                let status = call(&mut claude, "studio_status", json!({}));
                let problems = &status["untrusted_metadata"]["problems"];
                (*problems == json!([])).then_some(())
            });
        }
    }
}
