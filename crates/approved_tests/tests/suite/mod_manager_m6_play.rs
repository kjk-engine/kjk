//! Tests for milestone M6 of the mod manager: the mods of test play in kjk
//! Studio, and the way from Studio to the launcher.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use studio_core::launch::{self, build_test_profile, layer_of, read_base_profile};
use studio_core::{Project, TestPlayMode};
use vfs::Game;
use vfs::profile::{LayerKind, Profile, ProfileLayer};

use crate::mod_manager_m1::{Temp, write_files};
use crate::mod_manager_m5_models::mod_toml;
use crate::mod_manager_m6_studio::open;

/// A mod in My mods that needs two others, as Studio opens it.
fn my_mod(temp: &Temp) -> Project {
    let folder = temp.0.join("studio/projects/my-mod");
    let toml = mod_toml("my-mod", Game::Kotor1);
    let toml = format!("{toml}\n[requires]\nmods = [\"beta\", \"gamma\"]\n");
    write_files(&folder, &[("mod.toml", toml.as_bytes())]);
    open(&folder).expect("opens the mod")
}

/// The names of the mods of a profile that are on, in the load order.
fn on(profile: &Profile) -> Vec<&str> {
    let on = profile.layers.iter().filter(|layer| layer.enabled);
    on.map(|layer| layer.name.as_str()).collect()
}

#[test]
fn test_play_keeps_the_players_mods_and_their_order() {
    let temp = Temp::new("m6-play-profile");
    let mut project = my_mod(&temp);
    for name in ["alpha", "beta", "gamma"] {
        let toml = mod_toml(name, Game::Kotor1);
        write_files(
            &temp.0.join("mods").join(name),
            &[("mod.toml", toml.as_bytes())],
        );
    }
    // The player has the mod in the profile already. It is off, one of its
    // files is hidden, and another mod loads after it.
    let layer = |name: &str, folder: &str, rest: &str| {
        format!(
            "\n[[layers]]\nname = \"{name}\"\nkind = \"mod_folder\"\npath = \"../{folder}/{name}\"\n{rest}\n"
        )
    };
    let text = [
        "schema_version = 1\nname = \"Mine\"\ngame = \"k1\"\n",
        "\n[[layers]]\nname = \"install\"\nkind = \"install\"\n",
        &layer("alpha", "mods", ""),
        &layer(
            "my-mod",
            "studio/projects",
            "enabled = false\nhidden_files = [\"override/a.2da\"]",
        ),
        &layer("beta", "mods", "enabled = false"),
    ]
    .concat();
    let file = temp.0.join("profiles/mine.toml");
    write_files(&temp.0, &[("profiles/mine.toml", text.as_bytes())]);
    let base = read_base_profile(&file).expect("reads the profile");
    let needs = needed(&project, &temp);
    assert_eq!(needs.len(), 2, "{needs:?}");

    let mine = || TestPlayMode::BaseProfile("mine".into());
    let players: &[&str] = &["install", "alpha", "gamma", "my-mod", "beta"];
    for (mode, profile, want) in [
        (TestPlayMode::ActiveProfile, Some(&base), players),
        (mine(), Some(&base), players),
        (
            TestPlayMode::CleanInstall,
            None,
            &["install", "beta", "gamma", "my-mod"],
        ),
    ] {
        project.test_play = mode.clone();
        let made = build_test_profile(&project, profile, &needs).expect("makes the profile");
        assert_eq!(on(&made), want, "{mode:?}");
        let own = made.layers.iter().find(|layer| layer.name == "my-mod");
        let own = own.expect("the project");
        assert_eq!(own.path.as_deref(), Some(project.folder.as_path()));
        assert_eq!(own.hidden_files.is_empty(), profile.is_none(), "{mode:?}");
        // The temporary profile is in another folder than the player's.
        for path in made.layers.iter().filter_map(|layer| layer.path.as_ref()) {
            assert!(path.is_absolute() && path.is_dir(), "{}", path.display());
        }
    }
    let mods = temp.0.join("mods");
    let layer_in = |folder: &Path| layer_of(&base, folder);
    assert_eq!(layer_in(&project.folder), None, "the mod is off there");
    assert_eq!(layer_in(&mods.join("alpha")).as_deref(), Some("alpha"));
    let after = std::fs::read_to_string(&file).expect("the player's profile");
    assert_eq!(after, text, "test play changes no profile");

    project.test_play = mine();
    let mut other = base.clone();
    other.game = Game::Kotor2;
    for (profile, says) in [(None, "Play menu"), (Some(&other), "is for another game")] {
        let why = build_test_profile(&project, profile, &needs).expect_err("no profile");
        assert!(why.contains(says), "{why}");
    }
    let why = build_test_profile(&project, Some(&base), &BTreeMap::<String, PathBuf>::new());
    assert!(why.expect_err("gamma is missing").contains("gamma"));
}

/// The paths of the mods that `project` needs, from the folder `mods`.
fn needed(project: &Project, temp: &Temp) -> BTreeMap<String, PathBuf> {
    let game = Game::from_key(&project.game).expect("a game");
    launch::find_required_mods(&project.requires_mods, game, &[temp.0.join("mods")])
}

/// Only the `mod.toml` of a mod, or its folder, says that it is the project. A
/// mod of the player whose layer has the same name stays in test play.
#[test]
fn only_the_project_makes_room_for_the_project() {
    let temp = Temp::new("m6-play-names");
    let mut project = my_mod(&temp);
    project.requires_mods.clear();
    let own = project.folder.clone();
    let copy = temp.0.join("library/my-mod");
    let old = temp.0.join("old/my-mod");
    let other = temp.0.join("other/other");
    write_files(&old, &[("override/a.tga", b"")]);
    for (folder, id) in [(&copy, "my-mod"), (&other, "other")] {
        let toml = mod_toml(id, Game::Kotor1);
        write_files(folder, &[("mod.toml", toml.as_bytes())]);
    }
    let gone = temp.0.join("gone/my-mod");
    type Layer<'a> = (&'a str, &'a Path, bool);
    // The layers of the player's profile, the layers of test play, and the
    // layer whose hidden files and place the project has.
    let cases: [(&[Layer], &[&str], Option<usize>); 6] = [
        (
            &[("my-mod", &own, true), ("z", &other, true)],
            &["my-mod", "z"],
            Some(0),
        ),
        (
            &[("copy", &copy, true), ("z", &other, true)],
            &["my-mod", "z"],
            Some(0),
        ),
        (
            &[("my-mod", &gone, true), ("z", &other, true)],
            &["my-mod", "z"],
            Some(0),
        ),
        // A folder without a mod.toml, and a mod with another id.
        (&[("my-mod", &old, true)], &["my-mod", "my-mod-2"], None),
        (&[("my-mod", &other, true)], &["my-mod", "my-mod-2"], None),
        // The layer that is on counts.
        (
            &[
                ("copy", &copy, true),
                ("z", &other, true),
                ("my-mod", &own, false),
            ],
            &["my-mod", "z"],
            Some(0),
        ),
    ];
    for (layers, want, from) in cases {
        let mut base = Profile::stock("Mine", Game::Kotor1);
        base.layers.clear();
        for (at, (name, path, enabled)) in layers.iter().enumerate() {
            base.layers.push(ProfileLayer {
                name: name.to_string(),
                kind: LayerKind::ModFolder,
                path: Some(path.to_path_buf()),
                namespace: None,
                enabled: *enabled,
                hidden_files: vec![format!("override/{at}.tga")],
            });
        }
        let made = build_test_profile(&project, Some(&base), &BTreeMap::new());
        let made = made.expect("makes the profile");
        assert_eq!(on(&made), want, "{layers:?}");
        let mine = made
            .layers
            .iter()
            .find(|layer| layer.path.as_ref() == Some(&own));
        let hidden = from.map(|at| format!("override/{at}.tga"));
        let mine = &mine.expect("the project").hidden_files;
        assert_eq!(mine.first(), hidden.as_ref(), "{layers:?}");
    }
}

/// A mod of KOTOR II is not the mod that a mod of KOTOR needs, also when both
/// have the same id.
#[test]
fn test_play_finds_the_needed_mods_of_its_own_game() {
    let temp = Temp::new("m6-play-game");
    let project = my_mod(&temp);
    let mods = temp.0.join("mods");
    for (folder, id, game) in [
        ("a-beta", "beta", Game::Kotor2),
        ("b-beta", "beta", Game::Kotor1),
        ("gamma", "gamma", Game::Kotor2),
    ] {
        let toml = mod_toml(id, game);
        write_files(&mods.join(folder), &[("mod.toml", toml.as_bytes())]);
    }
    let found = needed(&project, &temp);
    assert_eq!(
        found,
        BTreeMap::from([("beta".to_string(), mods.join("b-beta"))])
    );
}

/// The game reads a relative path in a profile from the folder of the profile.
/// Test play copies the profile into another folder, so the paths in the copy
/// are whole, also when `KJK_HOME` is a relative path.
#[cfg(unix)]
#[test]
fn a_copied_profile_has_whole_paths() {
    let temp = Temp::new("m6-play-relative");
    let text = "schema_version = 1\nname = \"Mine\"\ngame = \"k1\"\n
                [[layers]]\nname = \"alpha\"\nkind = \"mod_folder\"\npath = \"../mods/alpha\"\n";
    let toml = mod_toml("alpha", Game::Kotor1);
    write_files(
        &temp.0,
        &[
            ("profiles/mine.toml", text.as_bytes()),
            ("mods/alpha/mod.toml", toml.as_bytes()),
        ],
    );
    let here = std::env::current_dir().expect("the current folder");
    let up: PathBuf = here.ancestors().skip(1).map(|_| "..").collect();
    let whole = temp.0.join("profiles/mine.toml");
    let relative = up.join(whole.strip_prefix("/").expect("a path from the root"));
    assert!(relative.is_relative() && relative.is_file());
    let profile = read_base_profile(&relative).expect("reads the profile");
    let path = profile.layers[0].path.as_deref().expect("a path");
    assert!(path.is_absolute() && path.is_dir(), "{}", path.display());
}

#[test]
fn the_choice_of_test_play_is_in_the_project() {
    let temp = Temp::new("m6-play-choice");
    let mut project = my_mod(&temp);
    assert_eq!(project.test_play, TestPlayMode::ActiveProfile);
    // A mod that Studio never saved gets no new file from a choice.
    project
        .set_test_play(TestPlayMode::CleanInstall)
        .expect("chooses");
    let file = project.folder.join(".kjk-studio/project.toml");
    assert!(!file.exists());

    let start = "# My notes.\nhome_module = \"first\"\nhome_area = \"first_area\"\n";
    let end = "\n[[level]]\nmodule = \"first\"\narea = \"first_area\" # The only one.\n";
    write_files(
        &project.folder,
        &[(".kjk-studio/project.toml", [start, end].concat().as_bytes())],
    );
    let mut project = open(&project.folder).expect("opens the mod");
    for (mode, want) in [
        (
            TestPlayMode::BaseProfile("mine".into()),
            "test_play = \"base_profile\"\nbase_profile = \"mine\"\n",
        ),
        (TestPlayMode::CleanInstall, "test_play = \"clean\"\n"),
        (
            TestPlayMode::WithInstallOverrides,
            "test_play = \"with_install_overrides\"\n",
        ),
        (TestPlayMode::ActiveProfile, ""),
    ] {
        project.set_test_play(mode.clone()).expect("chooses");
        let text = std::fs::read_to_string(&file).expect("the file");
        assert_eq!(text, format!("{start}{want}{end}"));
        let again = open(&project.folder).expect("opens the mod");
        assert_eq!(again.test_play, mode);
    }
}

/// The two ways out of Studio, with stand-ins for `kjk` and for the launcher.
#[cfg(unix)]
mod with_studio {
    use serde_json::json;

    use super::*;
    use crate::mod_manager_m1::kjk;
    use crate::mod_manager_m6_agent::{Program, call};
    use crate::mod_manager_m6_pipe::{CLAUDE, soon};

    fn files_of(folder: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
        let mut files = BTreeMap::new();
        for entry in std::fs::read_dir(folder).expect("a folder").flatten() {
            let path = entry.path();
            if path.is_dir() {
                files.extend(files_of(&path));
            } else {
                let bytes = std::fs::read(&path).expect("a file");
                files.insert(path, bytes);
            }
        }
        files
    }

    #[test]
    fn studio_starts_the_game_with_the_mods_that_the_player_chose() {
        let kjk = kjk("m6-play-studio");
        kjk.add("alpha");
        let paths = kjk.paths();
        let program = Program::new(&kjk);
        let before = files_of(&paths.root.join("profiles"));
        let mut studio = program.start(&kjk, &["tsl", "course", "--project", "demo"], &[]);
        let mut claude = studio.connect(CLAUDE);
        let mut run = |lines: serde_json::Value| {
            let answer = call(&mut claude, "studio_run", json!({ "lines": lines }));
            assert_eq!(answer["ok"], true, "{answer}");
        };
        run(json!(["add box 1 2 0.5 2 2 1", "save"]));
        let settings = studio.projects.join("demo/.kjk-studio/project.toml");
        for (runs, (word, mods, kept)) in [
            (
                "",
                &["install", "override", "workshop", "alpha", "demo"][..],
                false,
            ),
            ("game", &["install", "demo"], true),
            (
                "default-tsl",
                &["install", "override", "workshop", "alpha", "demo"],
                true,
            ),
            (
                "active",
                &["install", "override", "workshop", "alpha", "demo"],
                false,
            ),
        ]
        .into_iter()
        .enumerate()
        {
            if !word.is_empty() {
                run(json!([format!("play profile {word}")]));
            }
            run(json!(["play"]));
            let started = soon("the start of the game", || {
                program.runs("play").get(runs).cloned()
            });
            assert!(started.contains("--stage=course"), "{started}");
            // The saves of a test are apart from the player's.
            let saves = std::fs::read_to_string(program.kjk.with_file_name("saves"));
            let test_saves = paths.root.join("studio/test-saves/demo");
            assert_eq!(
                saves.expect("where the saves go").trim(),
                test_saves.display().to_string()
            );
            let file = (started.split(' '))
                .find_map(|word| word.strip_prefix("--profile="))
                .unwrap_or_else(|| panic!("no profile: {started}"));
            let profile = Profile::from_file(Path::new(file)).expect("the temporary profile");
            assert_eq!(on(&profile), mods, "{word}");
            let project = profile.layers.last().expect("the project");
            assert_eq!(project.path, Some(studio.projects.join("demo")));
            let text = std::fs::read_to_string(&settings).expect("the choice");
            assert_eq!(text.contains("test_play"), kept, "{word}: {text}");
        }
        // Only the player opens the launcher.
        let refused = call(&mut claude, "studio_run", json!({ "lines": ["ui mods"] }));
        assert_eq!(refused["ok"], false, "{refused}");
        assert!(program.runs("--mods").is_empty());
        assert_eq!(before, files_of(&paths.root.join("profiles")));
    }

    /// The player has a profile with the name `Active` and one with the name
    /// `Game`. A mod for KOTOR II cannot use the third one, which is for KOTOR.
    #[test]
    fn a_profile_can_have_the_name_of_a_fixed_choice() {
        let kjk = kjk("m6-play-names-of-profiles");
        let program = Program::new(&kjk);
        let profiles = kjk.paths().root.join("profiles");
        let profile = |name: &str, game: Game| {
            let text = Profile::stock(name, game).to_toml();
            std::fs::write(profiles.join(format!("{name}.toml")), text).expect("a profile");
        };
        let mut studio = program.start(&kjk, &["tsl", "course", "--project", "demo"], &[]);
        let mut claude = studio.connect(CLAUDE);
        let settings = studio.projects.join("demo/.kjk-studio/project.toml");
        let mut chosen = |word: &str| {
            let line = format!("play profile {word}");
            let answer = call(
                &mut claude,
                "studio_run",
                json!({ "lines": [line, "save"] }),
            );
            assert_eq!(answer["ok"], true, "{answer}");
            let project = open(&studio.projects.join("demo")).expect("opens the project");
            assert!(settings.is_file());
            project.test_play
        };
        let named = |name: &str| TestPlayMode::BaseProfile(name.to_string());
        profile("game", Game::Kotor1);
        assert_eq!(chosen("game"), TestPlayMode::CleanInstall);
        assert_eq!(chosen("active"), TestPlayMode::ActiveProfile);
        profile("game", Game::Kotor2);
        profile("active", Game::Kotor2);
        for (word, want) in [
            ("game", named("game")),
            ("active", named("active")),
            ("--game", TestPlayMode::CleanInstall),
            ("--active", TestPlayMode::ActiveProfile),
        ] {
            assert_eq!(chosen(word), want, "{word}");
        }
    }

    #[test]
    fn manage_mods_opens_the_launcher_on_the_profile() {
        let kjk = kjk("m6-play-launcher");
        let root = &kjk.paths().root;
        let program = Program::new(&kjk);
        let at_start = |env: &[(&str, &Path)]| {
            let args = ["tsl", "course", "--project", "demo", "--cmds"];
            let mut studio =
                program.start(&kjk, &[&args[..], &["edit ui mods; quit"]].concat(), env);
            studio.ends();
            program.runs("--mods")
        };
        let nowhere = root.join("no-launcher");
        assert!(at_start(&[("KJK_LAUNCHER", &nowhere)]).is_empty());
        let log = std::fs::read_to_string(root.join("studio.log")).expect("the log");
        assert!(
            log.contains("kjk Studio cannot find the kjk launcher"),
            "{log}"
        );
        let want = "--mods --game tsl --profile default-tsl";
        assert_eq!(at_start(&[("KJK_LAUNCHER", &program.kjk)]), [want]);
        // The launcher writes its place into a file too.
        let file = json!({ "path": program.kjk }).to_string();
        std::fs::write(root.join("launcher.json"), file).expect("writes the file");
        assert_eq!(at_start(&[("KJK_LAUNCHER", &nowhere)]), [want, want]);
        assert_eq!(at_start(&[]), [want, want, want]);
    }
}
