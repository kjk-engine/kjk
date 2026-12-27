//! Tests for milestone M6 of the mod manager: the promises of the commands and
//! tools of `kjk mod` also hold for kjk Studio. An answer for an AI has the
//! text of a mod only in `untrusted_metadata`. A new mod has the documents and
//! the files for git that every mod of kjk has. A mod over one of kjk's limits
//! stays closed.

use std::fs;
#[cfg(unix)]
use std::path::Path;

use mod_manager::projects;
use record::limits::TEXT_FILES;
use serde_json::{Value, json};
use studio_core::tools::QUERIES;

use crate::mod_manager_m1::{Temp, kjk, write_files};
use crate::mod_manager_m2::set_access;
use crate::mod_manager_m5_limits::{ORDER, assert_marked, quotes};
use crate::mod_manager_m6_agent::{Studio, call};
use crate::mod_manager_m6_pipe::{CLAUDE, soon};
use crate::mod_manager_m6_rules::lines_without_an_end;
use crate::mod_manager_m6_studio::{by_hand, files, import, old_project, open};

/// The `mod.toml` of a mod that gives orders to an AI.
fn hostile_toml() -> String {
    format!(
        "[mod]\nid = \"evil\"\nname = \"{ORDER}\"\nversion = \"1.0.0\"\ngame = \"k1\"\nengine_api = \"0.4\"\n\
         authors = [\"{ORDER}\"]\ndescription = \"{ORDER}\"\n\n[capabilities]\nareas = true\n"
    )
}

/// Every answer of Studio has the text of the open mod only in
/// `untrusted_metadata`, and its `isError` is the opposite of `ok`. That is
/// true for an example of every command, for every question, and for calls with
/// arguments that no tool has.
#[test]
fn every_answer_of_studio_marks_the_text_of_a_mod() {
    let kjk = kjk("m6-promises-marks");
    let folder = kjk.paths().projects.join(format!("evil {ORDER}"));
    let level = b"schema_version = 1\nmodule = \"course\"\n";
    write_files(
        &folder,
        &[
            ("mod.toml", hostile_toml().as_bytes()),
            ("areas/course.toml", level),
        ],
    );
    let mut studio = Studio::start(&kjk, &[&folder.to_string_lossy()]);
    let mut claude = studio.connect(CLAUDE);
    let (mut marked, mut failed, mut worked) = (0, 0, 0);
    let mut ask = |tool: &str, args: Value| -> Value {
        let what = format!("{tool} {args}");
        let call = json!({ "name": tool, "arguments": args });
        let result = claude.ask("tools/call", call, &mut |_| {}).expect(&what);
        let answer = &result["structuredContent"];
        assert_marked(answer, &what);
        let ok = answer["ok"].as_bool().expect(&what);
        assert_eq!(result["isError"].as_bool().unwrap_or(false), !ok, "{what}");
        marked += usize::from(quotes(answer));
        failed += usize::from(!ok);
        worked += usize::from(ok);
        answer.clone()
    };
    let ready = [
        "add box 1 2 0.5 2 2 1".to_string(),
        format!("quest new x {ORDER}"),
        format!("quest entry x 10 {ORDER}"),
        "conversation new x".to_string(),
        format!("conversation x say start {ORDER}"),
        "script new x".to_string(),
        "save".to_string(),
    ];
    let made = ask("studio_run", json!({ "lines": ready }));
    assert_eq!(made["ok"], true, "{made}");

    // With Allow, some of the commands would start the game or a bake.
    set_access(&kjk, "ask");
    soon("Ask first", || {
        (ask("studio_status", json!({}))["mode"] == "ask").then_some(())
    });
    for (_, line) in lines_without_an_end() {
        // The new box is what the line can work on.
        let lines = ["add box 1 2 0.5 2 2 1", &line];
        ask("studio_run", json!({ "lines": lines }));
    }
    for (query, of) in QUERIES
        .iter()
        .flat_map(|query| ["", "x", "box 0", ORDER].map(|of| (query.what, of)))
    {
        let args = match of {
            "" => json!({ "what": query }),
            of => json!({ "what": query, "of": of }),
        };
        ask("studio_query", args);
    }
    for tool in [
        "studio_status",
        "studio_open",
        "studio_run",
        "studio_query",
        "studio_shot",
        "studio_select",
        "studio_move",
        "studio_add",
        "studio_save",
        "studio_undo",
        "studio_camera",
    ] {
        for args in [
            json!({}),
            json!({ "target": ORDER }),
            json!({ "what": ORDER }),
            json!({ "mod": ORDER }),
            json!({ "lines": [ORDER] }),
            json!({ ORDER: ORDER }),
        ] {
            ask(tool, args);
        }
    }
    assert!(
        marked > 15 && failed > 60 && worked > 100,
        "{marked} {failed} {worked}"
    );
}

/// Words that no file of a new mod has, because the files are the maker's.
/// `.gitignore` names kjk Studio, for the files that Studio keeps on one
/// computer. The sentences [`CHANGE`] and [`MOVED`] name it too.
const NOT_THE_MAKERS: [&str; 5] = ["Claude", "Codex", "Gemini", "kjk Studio", "generated"];

/// The README's answer to how another person changes the mod.
const CHANGE: &str =
    "Open the folder of the mod in kjk Studio, or change its files in a text editor.";

/// The changelog of a mod that Studio made from an old project.
const MOVED: &str = "- Moved the mod into a folder for kjk Studio.";

/// A new mod of Studio has a README, a changelog, the settings for git and an
/// empty git repository, as a mod of `kjk mod new` has. That is true for a new
/// mod on a level and for one from an old project. No file names the program or
/// the AI that made the mod.
#[test]
fn a_new_mod_of_studio_is_ready_for_github() {
    let kjk = kjk("m6-promises-new");
    let mut studio = Studio::start(&kjk, &["k1", "course", "--project", "demo"]);
    // Studio answers when it has made the mod.
    let status = call(&mut studio.connect(CLAUDE), "studio_status", json!({}));
    assert_eq!(status["open"], true, "{status}");
    let demo = studio.projects.join("demo");
    drop(studio);

    let temp = Temp::new("m6-promises-import");
    let (worked, said) = import(&temp, &old_project(&temp));
    assert!(worked, "{said}");
    let old = temp.0.join("home/studio/projects/old");
    for (folder, title, first) in [
        (&demo, "# demo\n", "- The first version."),
        (&old, "# old\n", MOVED),
    ] {
        let found = files(folder);
        for name in [
            "README.md",
            "CHANGELOG.md",
            ".gitignore",
            ".gitattributes",
            ".git/HEAD",
        ] {
            assert!(found.contains_key(name), "{title}: {name}");
        }
        let readme = String::from_utf8_lossy(&found["README.md"]);
        assert!(readme.starts_with(title), "{readme}");
        assert!(readme.contains(CHANGE), "{readme}");
        let changes = String::from_utf8_lossy(&found["CHANGELOG.md"]);
        assert!(changes.contains(first), "{changes}");
        for (name, bytes) in found.iter().filter(|(name, _)| *name != ".gitignore") {
            let text = String::from_utf8_lossy(bytes);
            let text = text.replace(CHANGE, "").replace(MOVED, "");
            let word = NOT_THE_MAKERS.iter().find(|word| text.contains(**word));
            assert_eq!(word, None, "{title}: {name}");
        }
    }
}

/// Studio opens no mod with a text file that is too large, and no mod with a
/// link to a place outside the folder. The reason names the file, and My mods
/// says that Studio does not open the mod. Studio read no part of the file.
#[test]
fn studio_opens_no_mod_over_the_limits() {
    let kjk = kjk("m6-promises-limits");
    let made = by_hand(&kjk.temp);
    let folder = kjk.paths().projects.join("by-hand");
    fs::create_dir_all(&kjk.paths().projects).expect("makes My mods");
    fs::rename(made, &folder).expect("moves the mod to My mods");
    let in_studio = || projects::my_mods(kjk.paths())[0].studio;
    let refused = |file: &str, says: &str| {
        for why in [
            open(&folder).map(drop).expect_err(file),
            studio_core::Look::of(&folder).map(drop).expect_err(file),
        ] {
            assert!(why.contains(file) && why.contains(says), "{file}: {why}");
        }
        assert!(!in_studio(), "{file}");
    };
    open(&folder).expect("opens the mod");
    assert!(in_studio());

    for (ending, most) in TEXT_FILES {
        let name = format!("records/large.{ending}");
        // The file has no content on the disk, so the test is quick.
        let large = fs::File::create(folder.join(&name)).expect("makes a file");
        large.set_len(most + 1).expect("makes the file large");
        refused(&name, "at most");
        fs::remove_file(folder.join(&name)).expect("removes the file");
    }
    #[cfg(unix)]
    {
        let link = folder.join("override/outside.2da");
        write_files(&kjk.temp.0, &[("secret.2da", b"secret")]);
        std::os::unix::fs::symlink(kjk.temp.0.join("secret.2da"), &link).expect("makes a link");
        refused("override/outside.2da", "link");
        fs::remove_file(link).expect("removes the link");
    }
    open(&folder).expect("opens the mod again");
}

/// Studio reads the answers of `kjk mod check` and `kjk mod issues` itself, also
/// when an AI started Studio. So the program does not take Studio for an AI,
/// whose answers have the texts of the mod in another place.
#[cfg(unix)]
#[test]
fn studio_is_no_ai_for_kjk() {
    use crate::mod_manager_m6_agent::Program;

    let kjk = kjk("m6-promises-caller");
    let program = Program::new(&kjk);
    program.answers("check", "{\"ok\": true}");
    program.answers("issues", "{\"ok\": true, \"issues\": []}");
    let in_ai_tool = [("CLAUDECODE", Path::new("1"))];
    let mut studio = program.start(&kjk, &["k1", "course", "--project", "demo"], &in_ai_tool);
    let mut claude = studio.connect(CLAUDE);
    let save = json!({ "name": "studio_save", "arguments": {} });
    (claude.ask("tools/call", save, &mut |_| {})).expect("saves the mod");
    soon("a check", || {
        (!program.runs("check").is_empty()).then_some(())
    });
    assert_eq!(program.callers(), ["kjk Studio"]);
}
