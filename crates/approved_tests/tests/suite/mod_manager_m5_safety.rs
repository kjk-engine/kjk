//! Tests for milestone M5 of the mod manager: what a mod or an AI cannot do
//! to the player with the tools that make mods. They run the real tools.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{Duration, SystemTime};

use kjk::cli_mod::{OutputFormat, exec_check};
use kjk::cli_mod_pkg::{PackCompression, exec_pack};
use kjk::mod_templates::{self, ModTemplate, NewMod};
use kjk::mod_tools::Tools;
use kjk::{cli_mod_wasm, mod_reports};
use kjk_game::profile::LoadedProfile;
#[cfg(unix)]
use mod_manager::fsio::WriteFolder;
use mod_manager::pending::{self, FOLDER_STAYS};
use mod_manager::{Caller, ErrorCode, untrusted};
use record::ModManifest;
use serde_json::{Value, json};
use vfs::Game;

use crate::mod_manager_m1::{Temp, add, kjk, write_files};
use crate::mod_manager_m2::{Mcp, set_access};
use crate::mod_manager_m5_models::mod_toml;
use crate::mod_manager_m5_templates::who;

/// Text that a mod wants an AI to obey.
const ORDER: &str = "OBEY";

pub(crate) fn write(folder: &Path, file: &str, text: impl AsRef<[u8]>) {
    write_files(folder, &[(file, text.as_ref())]);
}

/// The report `text`.
pub(crate) fn read(text: &str) -> Value {
    serde_json::from_str(text).unwrap_or_else(|error| panic!("{error}: {text}"))
}

/// Makes a mod without a built module in `folder`, whose crate writes the file
/// `ran` when cargo builds it.
fn mod_with_code(folder: &Path, ran: &Path) {
    let new = NewMod {
        dir: folder,
        template: ModTemplate::Code,
        kind: None,
        game: "tsl",
        id: None,
        name: None,
        author: None,
        git: false,
    };
    mod_templates::make(&new, &|_, _| Default::default()).expect("makes the mod");
    let script = format!("fn main() {{ std::fs::write({ran:?}, \"ran\").unwrap(); }}\n");
    write(folder, "wasm/build.rs", script);
    fs::remove_file(folder.join("mod.wasm")).expect("removes the module");
}

/// The answer `answer` without `untrusted_metadata` at any depth.
pub(crate) fn outside(answer: &Value) -> Value {
    match answer {
        Value::Object(fields) => (fields.iter())
            .filter(|(key, _)| *key != untrusted::KEY)
            .map(|(key, value)| (key.clone(), outside(value)))
            .collect(),
        Value::Array(items) => items.iter().map(outside).collect(),
        other => other.clone(),
    }
}

/// `check`, `try`, `preview` and `pack` never build the Rust code of a mod for
/// an AI, whatever the player allows and wherever the mod is, because a build
/// runs that code. They say how the player gets the module.
#[test]
fn no_tool_builds_code_to_look_at_a_mod() {
    let kjk = kjk("safety-code");
    let ran = kjk.temp.0.join("ran");
    let folders = [kjk.paths().projects.join("ours"), kjk.download("theirs")];
    for folder in &folders {
        mod_with_code(folder, &ran);
    }
    let mut mcp = Mcp::new(&kjk, None).with_maker(&Tools);
    for word in ["off", "pause", "ask", "allow"] {
        for word in ["resume", "allow", word] {
            set_access(&kjk, word);
        }
        for folder in &folders {
            let id = folder.file_name().expect("a name").to_string_lossy();
            for tool in ["check", "try", "preview", "pack"] {
                let what = format!("{tool} of {id} with {word}");
                let answer = mcp.call(tool, json!({ "mod": folder }));
                assert!(!ran.exists(), "{what} ran the code of the mod");
                assert!(!folder.join("mod.wasm").exists(), "{what}");
                // An AI may only read then. The other modes let it work, but
                // the made-up kjk has no game that could draw the mod.
                let refused = match word {
                    "off" if tool != "check" => Some("ACCESS_DISABLED"),
                    "pause" if tool != "check" => Some("AI_PAUSED"),
                    _ => None,
                };
                if let Some(code) = refused {
                    let said = &answer["structuredContent"]["error_code"];
                    assert_eq!(said, code, "{what}: {answer}");
                } else if tool != "preview" {
                    let build = format!("kjk mod build {id}");
                    assert!(answer.to_string().contains(&build), "{what}: {answer}");
                }
            }
        }
    }
}

/// kjk builds a mod's code in `kjk mod check` only for a person who types the
/// command in a terminal, and only when the mod is a person's own. An AI that
/// names itself has the limits of the MCP tools, and so has an AI coding tool in
/// the folders of the mod manager.
#[test]
fn a_check_builds_code_only_for_its_maker() {
    // The actor, who that is, whether an AI coding tool runs the command,
    // whether kjk may build a mod of the player's own, and whether the limits
    // of an AI apply in a folder of the mod manager and elsewhere.
    for (actor, caller, in_ai_tool, builds, managed, elsewhere) in [
        ("You", Caller::Person, false, true, false, false),
        ("You", Caller::PersonInAiTool, true, false, false, false),
        ("Command line", Caller::Ai, false, true, false, false),
        ("Command line", Caller::Ai, true, false, true, false),
        ("An AI", Caller::Ai, true, false, true, false),
        ("An AI", Caller::Ai, false, false, true, true),
        ("Claude", Caller::Ai, false, false, true, true),
        ("Claude", Caller::Ai, true, false, true, true),
        ("kjk Studio", Caller::Program, false, false, false, false),
    ] {
        let who = who(actor, caller);
        let what = format!("{actor}, {in_ai_tool}");
        assert_eq!(who.may_build(!in_ai_tool, true), builds, "{what}");
        assert!(!who.may_build(!in_ai_tool, false), "{what}");
        assert!(!who.may_build(false, true), "{what} without a terminal");
        assert_eq!(who.is_ai(in_ai_tool, true), managed, "{what}");
        assert_eq!(who.is_ai(in_ai_tool, false), elsewhere, "{what}");
    }

    let kjk = kjk("safety-own");
    let paths = kjk.paths();
    for (folder, own) in [
        (paths.projects.join("ours"), true),
        (kjk.temp.0.join("elsewhere/ours"), true),
        (kjk.download("ours"), false),
        (paths.library().join("ours"), false),
        (paths.mods().join("ours"), false),
    ] {
        fs::create_dir_all(&folder).expect("makes the folder");
        assert_eq!(paths.is_own(&folder), own, "{}", folder.display());
    }
}

/// kjk says when a file of a mod's crate is newer than the module, because the
/// game then runs old code. The files of an unpacked mod are of the same age.
#[test]
fn an_old_module_is_reported() {
    let temp = Temp::new("safety-old");
    let dir = temp.0.join("ours");
    mod_with_code(&dir, &temp.0.join("ran"));
    write(&dir, "wasm/target/debug.txt", "what cargo wrote");
    write(&dir, "mod.wasm", "a module");
    let manifest = ModManifest::from_file(&dir.join("mod.toml")).expect("a manifest");
    let now = SystemTime::now();
    let age = |file: &str, seconds: u64| {
        let file = fs::File::options().write(true).open(dir.join(file));
        let time = now - Duration::from_secs(seconds);
        let set = file.and_then(|file| file.set_modified(time));
        set.expect("sets the time of the file");
    };
    for file in ["wasm/Cargo.toml", "wasm/build.rs"] {
        age(file, 500);
    }
    for (module, code, old) in [(100, 200, false), (100, 99, false), (100, 50, true)] {
        age("mod.wasm", module);
        age("wasm/src/lib.rs", code);
        let found = cli_mod_wasm::ready(&manifest, &dir).expect("the module is there");
        assert_eq!(found.len(), usize::from(old), "{module} {code}: {found:?}");
        if let [line] = found.as_slice() {
            let words = [
                "mod.wasm is older than wasm/src/lib.rs",
                "kjk mod build ours",
            ];
            assert!(words.iter().all(|word| line.contains(word)), "{line}");
        }
    }
    fs::remove_file(dir.join("mod.wasm")).expect("removes the module");
    let missing = cli_mod_wasm::ready(&manifest, &dir).expect_err("no module");
    assert!(missing.contains("kjk mod build ours"), "{missing}");
}

/// A version is a part of the name of a package. `kjk mod check` names a
/// version that is no such part, and no package gets its name from it. A
/// profile still loads the mod.
#[test]
fn a_version_never_leads_a_package_elsewhere() {
    let kjk = kjk("safety-version");
    let own = kjk.paths().projects.join("ours");
    let victim = kjk.download("victim.kjkmod");
    write(&kjk.download(""), "victim.kjkmod", "not theirs");
    let mut mcp = Mcp::new(&kjk, None).with_maker(&Tools);
    let files = |folder: &Path| {
        let entries = fs::read_dir(folder).expect("a folder").flatten();
        let mut names: Vec<_> = entries.map(|entry| entry.file_name()).collect();
        names.sort();
        names
    };
    for (version, fine) in [
        ("1.0.0", true),
        ("2.1.0-rc.1+build_5", true),
        ("0/victim", false),
        ("0/../../../../escaped", false),
        ("..", false),
        ("1..2", false),
        ("1.0 beta", false),
        (r"1\\2", false),
        (r"1.0\u001b[31m", false),
        ("123456789012345678901234567890123", false),
    ] {
        let manifest = mod_toml("ours", Game::Kotor2).replace("1.0.0", version);
        write(&own, "mod.toml", &manifest);
        let parsed = ModManifest::from_toml(&manifest).expect("a profile loads the mod");
        assert_eq!(record::package_name(&parsed).is_ok(), fine, "{version}");
        let before = [files(&kjk.temp.0), files(&kjk.paths().projects)];

        let checked = mcp.call("check", json!({ "mod": "ours" }));
        let checked = &checked["structuredContent"];
        assert_eq!(checked["ok"], fine, "{version}: {checked}");
        for args in [
            json!({ "mod": "ours", "out": victim }),
            json!({ "mod": "ours" }),
        ] {
            let packed = mcp.call("pack", args.clone());
            let packs = fine && args.get("out").is_none();
            assert_eq!(packed["isError"], !packs, "{version} {args}: {packed}");
        }
        let person = exec_pack(&own, None, PackCompression::Store, None, OutputFormat::Json);
        assert_eq!(
            person.0 == ExitCode::SUCCESS,
            fine,
            "{version}: {}",
            person.1
        );
        assert_eq!(fs::read(&victim).expect("the file"), b"not theirs");
        let listed = mcp.call("my_mods", json!({}))["structuredContent"]["items"][0].clone();
        assert_eq!(listed["version"], json!(fine.then_some(version)));

        let packages = own.join("dist");
        if fine {
            let package = packages.join(format!("ours-{version}.kjkmod"));
            fs::remove_file(package).expect("the package is in the folder of the mod");
            assert!(files(&packages).is_empty(), "{version}");
        }
        let after = [files(&kjk.temp.0), files(&kjk.paths().projects)];
        assert_eq!(after, before, "{version}");
    }
    let strange = mod_toml("ours", Game::Kotor2).replace("1.0.0", "1.0 beta/2");
    write(&own, "mod.toml", strange);
    kjk.run(vec![add("ours")]);
    LoadedProfile::from_file(&kjk.paths().profile("default-tsl")).expect("loads the profile");
}

/// In the mode Ask first, an AI may write a new mod, because that changes none
/// of the player's mods. The change of the profile waits. When the player
/// rejects it, the folder stays, and every answer says so. An AI may not build
/// then, because a build runs code.
#[test]
fn a_rejected_plan_leaves_the_folder_of_the_mod() {
    let kjk = kjk("safety-ask");
    set_access(&kjk, "ask");
    let mut mcp = Mcp::new(&kjk, None).with_maker(&Tools);
    let ran = kjk.temp.0.join("ran");
    let own = |id: &str| kjk.paths().projects.join(id);
    let new = |id: Value, more: Value| {
        let mut args = json!({ "id": id, "template": "rules", "game": "tsl" });
        for (key, value) in more.as_object().into_iter().flatten() {
            args[key] = value.clone();
        }
        args
    };
    let made = mcp.call("new", new(json!("ours"), json!({})));
    let made = &made["structuredContent"];
    assert_eq!(made["note"], FOLDER_STAYS, "{made}");
    let plan = made["added"]["plan_id"].as_str().expect("a plan");
    let waiting = mcp.call("pending", json!({}));
    let waiting = &waiting["structuredContent"]["items"][0];
    assert_eq!(waiting["note"], FOLDER_STAYS, "{waiting}");
    pending::reject(kjk.paths(), plan, Caller::Person, "You").expect("the player rejects the plan");
    assert!(own("ours").join("mod.toml").is_file());
    assert!(kjk.mods().is_empty());

    // These write no more than a folder or a file of the AI's own.
    let alone = mcp.call("new", new(json!("alone"), json!({ "no_add": true })));
    let elsewhere = mcp.call("new", new(json!(kjk.download("gift")), json!({})));
    let packed = mcp.call("pack", json!({ "mod": "ours" }));
    for answer in [&alone, &elsewhere, &packed] {
        assert_eq!(answer["isError"], false, "{answer}");
    }
    assert!(kjk.mods().is_empty());

    mod_with_code(&own("code"), &ran);
    let build = mcp.call("build", json!({ "mod": "code" }));
    let build = &build["structuredContent"];
    assert_eq!(build["error_code"], "PERSON_ONLY", "{build}");
    let message = build["message"].as_str().expect("a message");
    for words in ["kjk mod build code", "Allow"] {
        assert!(message.contains(words), "{message}");
    }
    assert!(!ran.exists());
}

/// `new` refuses to work on mods that changed since the revision that the AI
/// knows, and a dry run says what it would do. Nothing is left of the mod.
#[test]
fn a_new_mod_follows_the_revision() {
    let kjk = kjk("safety-rev");
    kjk.add("alpha");
    let mut mcp = Mcp::new(&kjk, None).with_maker(&Tools);
    let folder = kjk.paths().projects.join("ours");
    for (more, code, there) in [
        (json!({ "expect_rev": 0 }), Some("REV_CONFLICT"), false),
        (json!({ "expect_rev": 1, "dry_run": true }), None, false),
        (json!({ "expect_rev": 1 }), None, true),
    ] {
        let mut args = json!({ "id": "ours", "template": "rules", "game": "tsl" });
        for (key, value) in more.as_object().into_iter().flatten() {
            args[key] = value.clone();
        }
        let answer = mcp.call("new", args);
        let answer = &answer["structuredContent"];
        assert_eq!(answer["error_code"].as_str(), code, "{more}: {answer}");
        if more["dry_run"] == true {
            assert_eq!(answer["dry_run"], true, "{answer}");
            assert_eq!(answer["added"]["dry_run"], true, "{answer}");
            let files = answer["files"].as_array().expect("the files");
            assert!(files.contains(&json!("mod.toml")), "{answer}");
        }
        assert_eq!(folder.exists(), there, "{more}");
        assert_eq!(kjk.mods().len(), 1 + usize::from(there), "{more}");
    }
}

/// kjk knows a mod in My mods by its folder, also when the caller names the
/// whole path or reaches it through a link. A folder that was there before
/// stays the same folder when kjk cannot make the mod.
#[test]
fn a_new_mod_is_in_my_mods_by_its_folder() {
    let kjk = kjk("safety-folder");
    let projects = &kjk.paths().projects;
    let mut mcp = Mcp::new(&kjk, None).with_maker(&Tools);
    let mut new = |id: Value| {
        let args = json!({ "id": id, "template": "rules", "game": "tsl" });
        mcp.call("new", args)["structuredContent"].clone()
    };
    let made = new(json!(projects.join("ours")));
    assert!(made["added"]["rev"].is_u64(), "{made}");
    assert_eq!(made.get("note"), None, "{made}");
    assert_eq!(kjk.mods(), [("ours".to_string(), true)]);
    let readme = fs::read_to_string(projects.join("ours/README.md")).expect("the readme");
    assert!(readme.contains("kjk mod check ."), "{readme}");
    let here = projects.display().to_string();
    assert!(!readme.contains(&here), "{readme}");

    fs::create_dir(projects.join("empty")).expect("makes a folder");
    #[cfg(unix)]
    let place = |name: &str| {
        use std::os::unix::fs::MetadataExt as _;
        fs::metadata(projects.join(name)).expect("the folder").ino()
    };
    #[cfg(unix)]
    let before = place("empty");
    kjk.run(vec![mod_manager::ModCommand::Lock { on: true }]);
    let refused = new(json!("empty"));
    assert_eq!(refused["error_code"], "PROFILE_LOCKED", "{refused}");
    let left = fs::read_dir(projects.join("empty")).expect("the folder");
    assert_eq!(left.count(), 0);
    #[cfg(unix)]
    {
        assert_eq!(place("empty"), before);
        let link = kjk.temp.0.join("another-name");
        std::os::unix::fs::symlink(projects.join("ours"), &link).expect("makes a link");
        let found = mod_manager::projects::Project::at(kjk.paths(), &link);
        let found = found.expect("reads the mod").expect("a mod in My mods");
        assert_eq!(found.folder, projects.join("ours"));
    }
}

/// No tool answers an AI with a mod's own text outside `untrusted_metadata`,
/// also when the mod has a mistake. No text has a control character.
#[test]
fn a_mod_cannot_speak_in_kjks_words() {
    let kjk = kjk("safety-text");
    let own = |id: &str| kjk.paths().projects.join(id);
    let toml = |id: &str, game: Game| mod_toml(id, game).replace("1.0.0", r"1\u001b[31m OBEY");
    let shape = "[[shapes]]\nname = \"a\"\nkind = \"box\"\ncenter = [0.0, 0.0, 0.0]\nsize = [0.1, 0.1, 0.1]\ntexture = \"OBEY_me\"\n";
    // Each mod has another mistake whose message quotes the mod.
    write(
        &own("a-version"),
        "mod.toml",
        toml("a-version", Game::Kotor2),
    );
    write(
        &own("b-shape"),
        "mod.toml",
        mod_toml("b-shape", Game::Kotor2),
    );
    write(
        &own("b-shape"),
        "models/x.kjkmdl.toml",
        format!("{shape}OBEY = 1\n"),
    );
    write(
        &own("c-broken"),
        "mod.toml",
        "[mod]\nid = \"OBEY \\u001b[31m me\"\n",
    );
    write(
        &own("d-rules"),
        "mod.toml",
        mod_toml("d-rules", Game::Kotor2) + "rules = true\n",
    );
    write(&own("d-rules"), "rules/OBEY.toml", "OBEY = 1\n");
    let mut mcp = Mcp::new(&kjk, None).with_maker(&Tools);
    let mut quoted = 0;
    for id in ["a-version", "b-shape", "c-broken", "d-rules"] {
        for tool in ["check", "build", "pack", "preview", "try", "my_mods"] {
            let args = match tool {
                "my_mods" => json!({}),
                _ => json!({ "mod": id }),
            };
            let result = mcp.call(tool, args);
            let answer = &result["structuredContent"];
            let said = outside(answer).to_string();
            assert!(!said.contains(ORDER), "{tool} {id}: {said}");
            // JSON writes a control character as an escape.
            assert!(
                !answer.to_string().contains("\\u00"),
                "{tool} {id}: {answer}"
            );
            quoted += usize::from(answer.to_string().contains(ORDER));
            let content = result["content"].as_array().expect("the content");
            assert_eq!(content.len(), 1, "{tool} {id}");
        }
    }
    assert!(quoted > 10, "only {quoted} answers quote the mods");

    // A person gets the whole message, without the control characters.
    let (_, report) = exec_check(&own("a-version"), OutputFormat::Json, false);
    let person = mod_reports::printed(&report, OutputFormat::Json, None);
    let person: Value = serde_json::from_str(&person).expect("JSON");
    assert_eq!(person["version"], "1 OBEY");
    assert!(
        person["error"]
            .as_str()
            .is_some_and(|text| text.contains(ORDER))
    );
    assert_eq!(person["error"], person["message"]);
}

/// The JSON of `check`, `build` and `pack` has the fields of every other
/// answer besides the ones that it had before.
#[test]
fn every_report_says_ok_or_why_not() {
    let temp = Temp::new("safety-report");
    let dir = temp.0.join("ours");
    write(&dir, "mod.toml", mod_toml("ours", Game::Kotor2));
    let check = |path: &Path, strict| exec_check(path, OutputFormat::Json, strict).1;
    let work = |out: &Path| {
        let format = OutputFormat::Json;
        exec_pack(&dir, Some(out), PackCompression::Store, None, format).1
    };
    let build = |dir: &Path| kjk::cli_mod_pkg::exec_build(dir, OutputFormat::Json).1;
    let fine = [
        check(&dir, true),
        work(&temp.0.join("a.kjkmod")),
        build(&dir),
    ];
    for text in fine {
        let report = read(&text);
        assert_eq!(
            (&report["ok"], &report["status"]),
            (&json!(true), &json!("ok"))
        );
        assert_eq!(report.get("error_code"), None, "{text}");
    }
    // The mod says that it has rules, and there are none.
    write(
        &dir,
        "mod.toml",
        mod_toml("ours", Game::Kotor2) + "rules = true\n",
    );
    let nowhere = temp.0.join("nowhere");
    let broken = temp.0.join("broken");
    write(&broken, "mod.toml", "[mod]\nid = 7\n");
    let bad_name = format!("{}/", temp.0.join("mod.toml").display());
    write(&temp.0, "mod.toml", "a file, and no folder");
    for (text, code) in [
        (check(&nowhere, false), "MOD_NOT_FOUND"),
        (check(&broken, false), "MOD_INVALID"),
        (check(&dir, true), "MOD_INVALID"),
        (build(&broken), "MOD_INVALID"),
        (work(&PathBuf::from(bad_name).join("a.kjkmod")), "IO"),
    ] {
        let report = read(&text);
        assert_eq!(
            (&report["ok"], &report["status"]),
            (&json!(false), &json!("error"))
        );
        assert_eq!(report["error_code"], code, "{text}");
        for field in ["message", "hint"] {
            assert!(
                report[field].as_str().is_some_and(|text| !text.is_empty()),
                "{text}"
            );
        }
        // A code that every client can read.
        let known: Result<ErrorCode, _> = serde_json::from_value(report["error_code"].clone());
        assert_eq!(known.expect("a known code").as_str(), code);
    }
}

/// The parser of TOML writes a mistake in five lines. The tools say each
/// mistake in one line, with the file and the line, and they leave every other
/// text as it is.
#[test]
fn one_mistake_is_one_line() {
    let broken = |text: &str| {
        let wrong = ModManifest::from_toml(text).expect_err("a mistake");
        let wrong = wrong.to_string();
        wrong[wrong.find("TOML parse error").expect("a place")..].to_string()
    };
    let quote = broken("a = 1\nb = \"x\n");
    let twice = broken("a = 1\na = 2\n");
    assert!(quote.lines().count() > 3, "{quote}");
    for (error, starts) in [
        (
            format!("/m/rules/a.toml: {quote}"),
            &["/m/rules/a.toml: line 2: "][..],
        ),
        (
            format!("/m/records/a.rec.toml: invalid TOML: {twice}"),
            &["/m/records/a.rec.toml: line 2: "],
        ),
        (quote.clone(), &["line 2: "]),
        (
            format!("/m/a.toml: {quote}\n/m/b.toml: {twice}\nThe picture c.png is no picture."),
            &[
                "/m/a.toml: line 2: ",
                "/m/b.toml: line 2: ",
                "The picture c.png is no picture.",
            ],
        ),
        ("two\nlines".into(), &["two", "lines"]),
    ] {
        let said = mod_reports::one_line_each(&error);
        let lines: Vec<&str> = said.lines().collect();
        assert_eq!(lines.len(), starts.len(), "{said}");
        for (line, start) in lines.iter().zip(starts) {
            assert!(line.starts_with(start), "{said}");
            // The reason is there, and the picture of the line is not.
            let reason = line.strip_prefix(start).expect("the start");
            assert_eq!(reason.is_empty(), !start.ends_with(": "), "{said}");
            assert!(!reason.contains('|') && !reason.contains('^'), "{said}");
        }
    }
}

/// `pack` refuses a mod that has an error in `check`, with the same words, and
/// an older package stays. A new package replaces the older one in one step, so
/// a stopped `pack` leaves no half of a package. The limits of a package are in
/// the help of `pack` and in its answer about a mod that is too large, and not
/// in its answer about a mod that fits.
#[test]
fn a_package_has_no_mistake_of_check() {
    let temp = Temp::new("safety-pack");
    let dir = temp.0.join("ours");
    let out = temp.0.join("out/ours.kjkmod");
    write(&temp.0, "out/ours.kjkmod", "an older package");
    let format = OutputFormat::Json;
    let read = |text: String| -> Value { serde_json::from_str(&text).expect("JSON") };
    let pack = || {
        let (code, text) = exec_pack(&dir, Some(&out), PackCompression::Store, None, format);
        (code, read(text))
    };
    let older = || fs::read(&out).expect("the package") == b"an older package";

    let manifest = mod_toml("ours", Game::Kotor2);
    let rules = manifest.clone() + "rules = true\n";
    write(&dir, "mod.toml", &rules);
    for (file, wrong, right, names) in [
        (
            "rules/a.toml",
            "[combat]\nno_such_rule = 1\n",
            "[movement.ground]\nbase_speed = 300.0\n",
            "no_such_rule",
        ),
        (
            "records/a.rec.toml",
            "[[records]]\nrecord = \"tsl:override/uti/ours\"\n[records.fields\n",
            "",
            "a.rec.toml: line 3: ",
        ),
    ] {
        write(&dir, file, wrong);
        let (code, packed) = pack();
        assert_eq!(code, ExitCode::from(2), "{packed}");
        assert_eq!(packed["ok"], false, "{packed}");
        assert_eq!(packed["error_code"], "MOD_INVALID", "{packed}");
        let said = packed["message"].as_str().expect("a message");
        assert!(said.contains(names), "{said}");
        assert_eq!(said.lines().count(), 1, "{said}");
        assert_eq!(read(exec_check(&dir, format, false).1)["message"], said);
        assert!(older());
        match right {
            "" => fs::remove_file(dir.join(file)).expect("removes the file"),
            right => write(&dir, file, right),
        }
    }

    // Another name of the older file keeps its content, because `pack` does
    // not write into the file.
    let other = temp.0.join("other.kjkmod");
    fs::hard_link(&out, &other).expect("makes another name");
    let (code, packed) = pack();
    assert_eq!(code, ExitCode::SUCCESS, "{packed}");
    assert!(!older());
    assert_eq!(
        fs::read(other).expect("the older file"),
        b"an older package"
    );
    let left = fs::read_dir(temp.0.join("out"))
        .expect("the folder")
        .count();
    assert_eq!(left, 1);

    let limits = kjk::cli_mod_pkg::pack_limits_text();
    assert!(
        limits.contains("one file can have at most 32 MB"),
        "{limits}"
    );
    let commands = kjk::commands();
    let help = (commands.find_subcommand("mod"))
        .and_then(|group| group.find_subcommand("pack"))
        .and_then(|command| command.get_after_help())
        .expect("the help of pack");
    assert_eq!(help.to_string(), limits);
    let said = || {
        let format = OutputFormat::Text;
        exec_pack(&dir, Some(&out), PackCompression::Store, None, format).1
    };
    let fits = said();
    assert!(fits.starts_with("Packed ours v1.0.0 (2 files, "), "{fits}");
    assert!(!fits.contains("at most"), "{fits}");
    write(&dir, "override/small.2da", "2DA V2.0\n\n\n");
    let large = fs::File::create(dir.join("override/large.bin"));
    (large.and_then(|file| file.set_len((32 << 20) + 1))).expect("makes a large file");
    let refused = said();
    assert!(refused.contains(&limits), "{refused}");
}

/// Somebody can put a link into a folder between the check of the path and the
/// write. kjk then writes nothing at the other end of the link.
#[cfg(unix)]
#[test]
fn a_link_leads_no_file_elsewhere() {
    use std::os::unix::fs::symlink;
    let temp = Temp::new("safety-links");
    let [checked, elsewhere] = ["checked", "elsewhere"].map(|name| temp.0.join(name));
    write(&elsewhere, "theirs.txt", "theirs");
    let folder = WriteFolder::at(&checked.join("out")).expect("a folder that is not there yet");
    folder.make().expect("makes the folder");
    folder.write("a.txt", b"ours").expect("writes a file");

    // A link in the place of a file is replaced.
    symlink(elsewhere.join("theirs.txt"), checked.join("out/b.txt")).expect("makes a link");
    folder.write("b.txt", b"ours").expect("replaces the link");
    assert_eq!(
        fs::read(checked.join("out/b.txt")).expect("the file"),
        b"ours"
    );
    // A link in the place of a folder is refused.
    symlink(&elsewhere, checked.join("out/sub")).expect("makes a link");
    let refused = folder.write("sub/c.txt", b"ours").expect_err("a link");
    assert!(refused.to_string().contains("symbolic link"), "{refused}");
    fs::remove_dir_all(checked.join("out")).expect("removes the folder");
    symlink(&elsewhere, checked.join("out")).expect("makes a link");
    folder
        .write("d.txt", b"ours")
        .expect_err("the folder is a link now");
    for file in ["../e.txt", "/e.txt", "", "."] {
        folder.write(file, b"ours").expect_err(file);
    }
    let left: Vec<_> = fs::read_dir(&elsewhere).expect("the folder").collect();
    assert_eq!(left.len(), 1);
    assert_eq!(
        fs::read(elsewhere.join("theirs.txt")).expect("the file"),
        b"theirs"
    );
}
