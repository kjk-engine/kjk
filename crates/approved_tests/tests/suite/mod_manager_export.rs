//! Exporting a profile to a `.kjkprofile` file and importing one (plan
//! section 6.5): where a program may write the file, what an import takes
//! from a file that another player wrote, and what it refuses.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::Duration;

use mod_manager::access::{self, Caller, Change};
use mod_manager::export::{self, Exported};
use mod_manager::store;
use mod_manager::{ErrorCode, ModCommand, Reply, Request, Target, issues, query};
use serde_json::{Value, json};
use vfs::Game;
use vfs::profile::{IgnoredIssue, LayerKind, ManagerGroup, OrderRule, Profile, ProfileLayer};

use super::mod_manager_m1::{Kjk, add, kjk, write_files};
use super::mod_manager_m2::serve_with;

fn tsl() -> Target {
    Target {
        profile: None,
        game: Some("tsl".into()),
    }
}

/// Exports the active KOTOR II profile of `kjk` to `path`.
fn export(kjk: &Kjk, path: &Path, caller: Caller) -> mod_manager::Result<Exported> {
    export::export_profile(&kjk.service, &tsl(), path, caller)
}

fn import(path: &Path, name: Option<&str>) -> ModCommand {
    ModCommand::ProfileImport {
        path: path.into(),
        name: name.map(Into::into),
    }
}

/// The player imports `path` under the name in the file.
fn import_file(kjk: &Kjk, path: &Path) -> mod_manager::Result<Reply> {
    kjk.send(vec![import(path, None)], true, None)
}

/// The profile that the import `reply` made.
fn imported(kjk: &Kjk, reply: &Reply) -> Profile {
    let slug = reply.results[0]["profile"].as_str().expect("a slug");
    store::read_profile(kjk.paths(), slug).expect("reads the imported profile")
}

fn layer(name: &str, kind: LayerKind, path: Option<&str>) -> ProfileLayer {
    ProfileLayer {
        name: name.into(),
        kind,
        path: path.map(PathBuf::from),
        namespace: None,
        enabled: true,
        hidden_files: Vec::new(),
    }
}

fn mod_layer(name: &str) -> ProfileLayer {
    layer(name, LayerKind::ModFolder, Some("exported/x"))
}

/// Writes a `.kjkprofile` file with `profile` and the `[[mods]]` tables
/// `mods`, as a stranger could write it by hand.
fn stranger(kjk: &Kjk, profile: &Profile, mods: &str) -> PathBuf {
    let path = kjk.download("stranger.kjkprofile");
    let text = format!(
        "format_version = 1\nprofile = {}\n{mods}",
        Value::String(profile.to_toml())
    );
    fs::write(&path, text).expect("writes the file");
    path
}

/// The KOTOR II profile "Shared" with the mods `names`.
fn shared(names: &[&str]) -> Profile {
    let mut profile = Profile::stock("Shared", Game::Kotor2);
    profile
        .layers
        .extend(names.iter().map(|name| mod_layer(name)));
    profile
}

fn profile_count(kjk: &Kjk) -> usize {
    store::profile_slugs(kjk.paths()).len()
}

#[test]
fn an_export_and_an_import_match_the_library() {
    let kjk = kjk("export-import");
    kjk.add("alpha");
    let file = kjk.download("shared.kjkprofile");
    let exported = export(&kjk, &file, Caller::Ai).expect("exports to Downloads");
    assert_eq!((exported.mods, exported.local_mods), (1, 0));
    let raw = fs::read_to_string(&file).expect("reads the export");
    let temp = kjk.temp.0.display().to_string();
    assert!(!raw.contains(&temp), "{raw}");
    assert!(raw.contains("format_version = 1"), "{raw}");

    // Another kjk folder that has alpha uses its own copy.
    let other = super::mod_manager_m1::kjk("export-import-other");
    other.add("alpha");
    let reply = other.run(vec![import(&file, Some("Imported One"))]);
    assert_eq!(
        reply.results[0]["matched"],
        json!([{ "layer": "alpha", "library": other_key(&other) }])
    );
    assert_eq!(reply.results[0]["missing"], json!([]));
    let profile = imported(&other, &reply);
    assert_eq!(profile.name, "Imported One");
    assert!(!profile.manager.locked);
    let before = profile_count(&other);
    other.run(vec![ModCommand::Undo]);
    assert_eq!(profile_count(&other), before - 1);

    // A kjk folder without alpha pauses it with M109.
    let empty = super::mod_manager_m1::kjk("export-import-empty");
    let reply = empty.run(vec![import(&file, Some("Missing Mods"))]);
    assert_eq!(reply.results[0]["matched"], json!([]));
    assert_eq!(reply.results[0]["missing"][0]["layer"], "alpha");
    assert_eq!(reply.results[0]["missing"][0]["local"], false);
    let found = issues::offline(&imported(&empty, &reply), empty.paths());
    assert!(found.iter().any(|issue| issue.code == "M109"), "{found:?}");

    // A mod outside the library is marked as local.
    let mut profile = kjk.profile();
    let outside = kjk.temp.0.join("local-mod");
    write_files(&outside, &[("override/local.2da", b"local")]);
    profile.layers.push(layer(
        "local-mod",
        LayerKind::ModFolder,
        Some(&outside.display().to_string()),
    ));
    fs::write(kjk.paths().profile("default-tsl"), profile.to_toml()).expect("writes the profile");
    let file = kjk.download("with-local.kjkprofile");
    assert_eq!(
        export(&kjk, &file, Caller::Person)
            .expect("exports")
            .local_mods,
        1
    );
    let reply = empty.run(vec![import(&file, None)]);
    let missing = reply.results[0]["missing"].as_array().expect("a list");
    assert!(
        (missing.iter()).any(|item| item["layer"] == "local-mod" && item["local"] == true),
        "{missing:?}"
    );

    // `kjk mod serve` answers the same request.
    let served = serve_with(
        &kjk.service,
        &[json!({
            "id": 1,
            "op": "profile_export",
            "game": "tsl",
            "path": kjk.download("served.kjkprofile"),
        })],
    );
    assert_eq!(served[0]["ok"], true, "{served:?}");

    // A file that changes while its plan waits makes the plan stale.
    access::change(
        kjk.paths(),
        Change::parse("ask").expect("a word"),
        Caller::Person,
    )
    .expect("asks first");
    let waiting = kjk
        .send(vec![import(&file, Some("Planned"))], false, None)
        .expect("waits as a plan");
    let plan = waiting.pending.expect("a plan").plan_id;
    fs::write(&file, format!("{raw}\n# changed\n")).expect("changes the file");
    let error = (kjk.service)
        .approve(&plan, Caller::Person, &mut |_| {})
        .expect_err("the file changed");
    assert_eq!(error.code, ErrorCode::BadRequest);
}

/// The key of the only library entry.
fn other_key(kjk: &Kjk) -> String {
    let rows = query::library(kjk.paths(), false).expect("lists the library");
    assert_eq!(rows.len(), 1);
    rows[0].entry.key()
}

/// Every program that is not the player may only make one new
/// `.kjkprofile` file in Downloads, and only while the player lets an AI
/// change the mods.
#[test]
fn an_ai_exports_only_a_new_file_in_downloads() {
    for caller in [Caller::Ai, Caller::Program, Caller::PersonInAiTool] {
        let kjk = kjk(&format!("export-ai-{caller:?}"));
        kjk.add("alpha");
        let paths = kjk.paths();
        let mine = kjk.download("mine.kjkprofile");
        fs::write(&mine, "my own file").expect("writes");
        let state = fs::read(paths.mods().join("state.json")).expect("reads the state");
        for (path, code) in [
            (mine.clone(), ErrorCode::BadRequest),
            (kjk.download("shared.toml"), ErrorCode::BadRequest),
            (kjk.download(".kjkprofile"), ErrorCode::BadRequest),
            (paths.mods().join("state.json"), ErrorCode::BadRequest),
            (paths.mods().join("a.kjkprofile"), ErrorCode::PathDenied),
            (paths.projects.join("a.kjkprofile"), ErrorCode::PathDenied),
            (kjk.temp.0.join("a.kjkprofile"), ErrorCode::PathDenied),
        ] {
            let error = export(&kjk, &path, caller).expect_err("refused");
            assert_eq!(error.code, code, "{caller:?} {}", path.display());
        }
        assert_eq!(fs::read(&mine).expect("reads"), b"my own file");
        assert_eq!(
            fs::read(paths.mods().join("state.json")).expect("reads"),
            state
        );
        assert!(!paths.projects.join("a.kjkprofile").exists());

        // Each case: the access word, and the code of the refusal.
        for (word, refusal) in [
            ("ask", None),
            ("off", Some(ErrorCode::AccessDisabled)),
            ("allow", None),
            ("pause", Some(ErrorCode::AiPaused)),
        ] {
            let change = Change::parse(word).expect("an access word");
            access::change(paths, change, Caller::Person).expect("the player changes access");
            let file = kjk.download(&format!("{word}.kjkprofile"));
            let answer = export(&kjk, &file, caller);
            assert_eq!(answer.err().map(|error| error.code), refusal, "{word}");
            assert_eq!(file.exists(), refusal.is_none(), "{word}");
        }
        let left: Vec<_> = (fs::read_dir(kjk.download("")).expect("lists"))
            .map(|entry| entry.expect("an entry").file_name())
            .filter(|name| name.to_string_lossy().ends_with(".tmp"))
            .collect();
        assert!(left.is_empty(), "{left:?}");
    }
}

/// The player chose the file in the system's save dialog, which asks before
/// it replaces one. kjk's own folder is still no place for an export.
#[test]
fn the_player_replaces_an_export_but_no_file_of_kjk() {
    let kjk = kjk("export-player");
    kjk.add("alpha");
    let outside = kjk.temp.0.join("outside");
    fs::create_dir_all(&outside).expect("makes a folder");
    let file = outside.join("shared.kjkprofile");
    fs::write(&file, "an older export").expect("writes");
    export(&kjk, &file, Caller::Person).expect("replaces the older export");
    assert!(
        (fs::read_to_string(&file).expect("reads")).starts_with("format_version = 1"),
        "the new export"
    );
    #[allow(unused_mut)]
    let mut refused = vec![
        (outside.join("shared.toml"), ErrorCode::BadRequest),
        (
            kjk.paths().mods().join("shared.kjkprofile"),
            ErrorCode::PathDenied,
        ),
        (
            kjk.paths().library().join("new").join("shared.kjkprofile"),
            ErrorCode::PathDenied,
        ),
    ];
    #[cfg(unix)]
    {
        let link = outside.join("link");
        std::os::unix::fs::symlink(kjk.paths().mods(), &link).expect("links");
        refused.push((link.join("shared.kjkprofile"), ErrorCode::PathDenied));
    }
    for (path, code) in refused {
        let error = export(&kjk, &path, Caller::Person).expect_err("refused");
        assert_eq!(error.code, code, "{}", path.display());
        assert!(!path.exists(), "{}", path.display());
    }
}

/// A profile file names the mods and the parts of the game, and never a
/// path or a rules file on the computer that reads it.
#[test]
fn a_profile_file_names_no_other_file_of_the_computer() {
    let kjk = kjk("export-paths");
    let secret = kjk.temp.0.join("secret.txt");
    fs::write(&secret, "the secret").expect("writes");
    let secret = secret.display().to_string();
    let mut profile = kjk.profile();
    profile.rules_override = Some(PathBuf::from(&secret));
    profile
        .layers
        .push(layer("movie_duels", LayerKind::MovieDuels, Some(&secret)));

    // An import drops both paths, and keeps the part of the game.
    let reply = import_file(&kjk, &stranger(&kjk, &profile, "")).expect("imports");
    let taken = imported(&kjk, &reply);
    assert_eq!(taken.rules_override, None);
    let duels = (taken.layers.iter())
        .find(|layer| layer.kind == LayerKind::MovieDuels)
        .expect("keeps the part of the game");
    assert_eq!(duels.path, None);

    // An export writes neither path.
    fs::write(kjk.paths().profile("default-tsl"), profile.to_toml()).expect("writes the profile");
    let file = kjk.download("mine.kjkprofile");
    export(&kjk, &file, Caller::Person).expect("exports");
    let raw = fs::read_to_string(&file).expect("reads");
    assert!(!raw.contains("secret.txt"), "{raw}");
    assert!(raw.contains("movie_duels"), "{raw}");
}

/// kjk refuses a file that it would never write. The refusal does not
/// repeat the file's text, because an AI reads it.
#[test]
fn an_import_refuses_a_file_that_kjk_never_writes() {
    let kjk = kjk("import-refuses");
    let entry = |name: &str, more: &str| format!("\n[[mods]]\nlayer = {name:?}\n{more}");
    let many: Vec<String> = (0..2001).map(|n| format!("mod-{n}")).collect();
    let many: Vec<&str> = many.iter().map(String::as_str).collect();
    let too_many_entries: String = many.iter().map(|name| entry(name, "")).collect();
    let group = |name: &str| ManagerGroup {
        name: name.into(),
        mods: Vec::new(),
    };
    let with_groups = |names: &[&str]| {
        let mut profile = shared(&["alpha"]);
        profile.manager.groups = names.iter().map(|name| group(name)).collect();
        profile
    };
    let mut second_override = shared(&[]);
    (second_override.layers).push(layer("again", LayerKind::Override, None));
    let cases: Vec<(&str, Profile, String)> = vec![
        ("name", shared(&["Evil Marker"]), String::new()),
        ("escape", shared(&["evil\u{1b}[31mmarker"]), String::new()),
        ("dots", shared(&["evil..marker"]), String::new()),
        ("twice", shared(&["alpha", "alpha"]), String::new()),
        ("part", shared(&["override"]), String::new()),
        ("part alias", shared(&["movie-duels"]), String::new()),
        ("two parts", second_override, String::new()),
        ("many mods", shared(&many), String::new()),
        ("many entries", shared(&[]), too_many_entries),
        (
            "two entries",
            shared(&["alpha"]),
            entry("alpha", "") + &entry("alpha", ""),
        ),
        ("entry name", shared(&["alpha"]), entry("Evil Marker", "")),
        (
            "entry id",
            shared(&["alpha"]),
            entry("alpha", "id = \"marker..evil\"\nversion = \"1\"\n"),
        ),
        (
            "entry version",
            shared(&["alpha"]),
            entry("alpha", "id = \"alpha\"\nversion = \"../marker\"\n"),
        ),
        (
            "group name",
            with_groups(&[&"marker".repeat(12)]),
            String::new(),
        ),
        (
            "group twice",
            with_groups(&["Marker", "marker"]),
            String::new(),
        ),
        (
            "game",
            Profile::stock("Marker", Game::JediAcademy),
            String::new(),
        ),
    ];
    let before = profile_count(&kjk);
    for (case, profile, mods) in cases {
        let error = import_file(&kjk, &stranger(&kjk, &profile, &mods)).expect_err(case);
        assert_eq!(error.code, ErrorCode::BadRequest, "{case}");
        assert!(
            !error.message.to_lowercase().contains("marker"),
            "{case}: {}",
            error.message
        );
    }
    // Text that is no profile at all.
    for (case, text) in [
        ("version", "format_version = 99\nprofile = \"\"\n"),
        ("toml", "format_version = 1\nmarker marker\n"),
        (
            "profile",
            "format_version = 1\nprofile = \"marker marker\"\n",
        ),
        ("no profile", "format_version = 1\n"),
    ] {
        let file = kjk.download("broken.kjkprofile");
        fs::write(&file, text).expect("writes");
        let error = import_file(&kjk, &file).expect_err(case);
        assert_eq!(error.code, ErrorCode::BadRequest, "{case}");
        assert!(
            !error.message.contains("marker"),
            "{case}: {}",
            error.message
        );
    }
    assert_eq!(profile_count(&kjk), before);
}

/// The names of a stranger's file lose their control characters, and an
/// entry that names no mod of the profile is left out.
#[test]
fn an_import_cleans_what_a_stranger_wrote() {
    let kjk = kjk("import-cleans");
    kjk.add("alpha");
    let mut profile = shared(&["one", "two"]);
    let long = "very long ".repeat(20);
    profile.name = format!("Cool\u{1b}[2J\n{long}");
    let manager = &mut profile.manager;
    manager.locked = true;
    manager.pins = vec!["one".into(), "gone\u{7}".into()];
    manager.groups = vec![
        ManagerGroup {
            name: "Looks\u{1b}[31m\nnice".into(),
            mods: vec!["two".into(), "gone".into(), "one".into(), "two".into()],
        },
        ManagerGroup {
            name: "Late".into(),
            mods: vec!["one".into()],
        },
    ];
    manager.order_rules = [("one", "two"), ("one", "gone"), ("one", "one")]
        .map(|(first, then)| OrderRule {
            first: first.into(),
            then: then.into(),
        })
        .into();
    let ignored = |code: &str, mods: &[&str]| IgnoredIssue {
        code: code.into(),
        mods: mods.iter().map(|name| name.to_string()).collect(),
        stamps: vec!["0123456789abcdef".into(); mods.len()],
    };
    manager.ignored = vec![
        ignored("M202", &["one", "two"]),
        ignored("M202", &["one", "gone"]),
        ignored("M\u{1b}[2J", &["one", "two"]),
        ignored("M101", &["one", "two"]),
    ];
    manager.notes = [("one", "a\u{1b}[2Jnote"), ("gone", "other")]
        .map(|(name, note)| (name.to_string(), note.to_string()))
        .into();
    let mods = "\n[[mods]]\nlayer = \"one\"\nkey = \"INJECT\\n\\u001b[31m\"\nname = \"Mod\\u001b[2J One\"\nsource = \"one.zip\"\n";
    let reply = import_file(&kjk, &stranger(&kjk, &profile, mods)).expect("imports");

    let taken = imported(&kjk, &reply);
    assert!(taken.name.starts_with("Cool very long"), "{:?}", taken.name);
    assert!(taken.name.chars().count() <= 64, "{:?}", taken.name);
    let manager = &taken.manager;
    assert!(!manager.locked);
    assert_eq!(manager.pins, ["one"]);
    let groups: Vec<(&str, &[String])> = (manager.groups.iter())
        .map(|group| (group.name.as_str(), group.mods.as_slice()))
        .collect();
    let members = ["one".to_string(), "two".to_string()];
    assert_eq!(
        groups,
        [("Looks nice", members.as_slice()), ("Late", [].as_slice())]
    );
    assert_eq!(manager.order_rules.len(), 1);
    assert_eq!(manager.ignored, [ignored("M202", &["one", "two"])]);
    assert_eq!(manager.notes.len(), 1);
    assert_eq!(manager.notes["one"], "anote");

    // The reply keeps the mod's own name and the file's name for the
    // profile apart from kjk's text.
    let answer = &reply.results[0];
    assert_eq!(answer["name"], taken.name.as_str());
    let own = answer["untrusted_metadata"]["name"]
        .as_str()
        .expect("a name");
    assert!(own.starts_with("Cool") && own.len() > 100, "{own}");
    let missing = &answer["missing"][0];
    assert_eq!(missing["library"], Value::Null);
    assert_eq!(missing["untrusted_metadata"]["name"], "Mod One");
    let text = serde_json::to_string(&reply).expect("JSON");
    assert!(
        !text.contains("INJECT") && !text.contains("\\u001b"),
        "{text}"
    );
}

/// kjk plays KOTOR and KOTOR II with profiles. A profile for one of them
/// never reaches the other one.
#[test]
fn an_import_stays_with_the_game_of_its_file() {
    let kjk = kjk("import-game");
    // `named` has the same ID and version as the mod in the file, but it is
    // for the other game.
    let manifest = "[mod]\nid = \"named\"\nname = \"Named\"\nversion = \"1.0.0\"\ngame = \"k1\"\nengine_api = \"0.1\"\n";
    write_files(
        &kjk.download("named"),
        &[("mod.toml", manifest.as_bytes()), ("override/n.2da", b"n")],
    );
    let k1 = kjk.apply(Request {
        target: Target {
            profile: None,
            game: Some("k1".into()),
        },
        ..kjk.request(vec![
            ModCommand::ProfileNew {
                name: "K1".into(),
                game: "k1".into(),
                from: None,
            },
            ModCommand::ProfileUse { slug: "k1".into() },
            add(kjk.download("named")),
        ])
    });
    k1.expect("adds the KOTOR mod");
    let rows = query::library(kjk.paths(), false).expect("lists the library");
    let entry = rows[0].entry.clone();
    assert_eq!(entry.game.as_deref(), Some("k1"));
    let mods = format!(
        "\n[[mods]]\nlayer = \"named\"\nid = \"named\"\nversion = {:?}\ndigest = {:?}\n",
        entry.version, entry.digest
    );
    let file = stranger(&kjk, &shared(&["named"]), &mods);
    let reply = import_file(&kjk, &file).expect("imports");
    assert_eq!(reply.results[0]["matched"], json!([]));
    let profile = imported(&kjk, &reply);
    let found = issues::offline(&profile, kjk.paths());
    assert!(found.iter().any(|issue| issue.code == "M109"), "{found:?}");

    let error = kjk
        .apply(Request {
            target: Target {
                profile: None,
                game: Some("k1".into()),
            },
            ..kjk.request(vec![import(&file, None)])
        })
        .expect_err("the file is for KOTOR II");
    assert_eq!(error.code, ErrorCode::BadRequest);
    assert!(
        error.message.contains("for KOTOR II") && error.message.contains("for KOTOR."),
        "{}",
        error.message
    );
}

/// kjk reads only a regular file, and it never waits for one.
#[test]
fn an_import_reads_only_a_regular_file() {
    let kjk = kjk("import-regular");
    let folder = kjk.download("folder.kjkprofile");
    fs::create_dir_all(&folder).expect("makes a folder");
    let large = kjk.download("large.kjkprofile");
    fs::write(&large, vec![b'#'; 1024 * 1024 + 1]).expect("writes");
    #[allow(unused_mut)]
    let mut files = vec![folder, large, kjk.download("none.kjkprofile")];
    #[cfg(unix)]
    {
        let pipe = kjk.download("pipe.kjkprofile");
        let made = std::process::Command::new("mkfifo").arg(&pipe).status();
        assert!(made.expect("runs mkfifo").success());
        files.push(pipe);
    }
    for file in files {
        let (sent, answers) = mpsc::channel();
        let service = kjk.service.clone();
        let request = kjk.request(vec![import(&file, None)]);
        std::thread::spawn(move || sent.send(service.apply(&request, &mut |_| {}).is_err()));
        assert_eq!(
            answers.recv_timeout(Duration::from_secs(20)),
            Ok(true),
            "{}",
            file.display()
        );
    }
}

/// An export keeps the player's groups, pins and order rules. It renames a
/// mod whose name no import accepts.
/// An import keeps every combat mode that the command `combat-mode` accepts,
/// also an ID that is no name for a profile file.
#[test]
fn an_import_keeps_every_combat_mode() {
    let kjk = kjk("import-modes");
    for (mode, kept) in [
        ("ja", true),
        ("advanced", true),
        (mod_manager::bus::CLASSIC_MODE, true),
        ("my--combat", true),
        ("aux.combat", true),
        ("a..b", true),
        ("no mode!", false),
        ("../up", false),
        ("", false),
    ] {
        let mut profile = shared(&[]);
        profile.foundation.combat_mode = Some(mode.into());
        let file = stranger(&kjk, &profile, "");
        let reply = import_file(&kjk, &file).expect(mode);
        let found = imported(&kjk, &reply).foundation.combat_mode;
        assert_eq!(found.as_deref(), kept.then_some(mode), "{mode}");
    }
}

#[test]
fn an_export_keeps_the_choices_and_makes_plain_names() {
    let kjk = kjk("export-names");
    kjk.add("alpha");
    kjk.add("beta");
    let alpha = kjk.profile();
    let mut profile = alpha.clone();
    let renamed = |name: &str| match name {
        "alpha" => "My Textures!".to_string(),
        "beta" => "Override".to_string(),
        other => other.to_string(),
    };
    for layer in &mut profile.layers {
        layer.name = renamed(&layer.name);
    }
    let manager = &mut profile.manager;
    manager.pins = vec!["Override".into()];
    manager.groups = vec![ManagerGroup {
        name: "Looks".into(),
        mods: vec!["My Textures!".into(), "Override".into()],
    }];
    manager.order_rules = vec![OrderRule {
        first: "My Textures!".into(),
        then: "Override".into(),
    }];
    manager.notes = [("Override".to_string(), "keep".to_string())].into();
    fs::write(kjk.paths().profile("default-tsl"), profile.to_toml()).expect("writes the profile");
    let file = kjk.download("named.kjkprofile");
    export(&kjk, &file, Caller::Person).expect("exports");
    let reply = import_file(&kjk, &file).expect("imports kjk's own file");
    assert_eq!(
        reply.results[0]["matched"].as_array().map(Vec::len),
        Some(2),
        "{:?}",
        reply.results
    );
    let taken = imported(&kjk, &reply);
    let names: Vec<&str> = (taken.layers.iter())
        .map(|layer| layer.name.as_str())
        .collect();
    assert_eq!(
        names,
        [
            "install",
            "override",
            "workshop",
            "my-textures",
            "override-2"
        ]
    );
    let manager = &taken.manager;
    assert_eq!(manager.pins, ["override-2"]);
    assert_eq!(manager.groups[0].mods, ["my-textures", "override-2"]);
    assert_eq!(manager.order_rules[0].then, "override-2");
    assert_eq!(manager.notes["override-2"], "keep");
    // The profile that kjk exported stays as it was.
    assert_eq!(kjk.profile(), profile);
}
