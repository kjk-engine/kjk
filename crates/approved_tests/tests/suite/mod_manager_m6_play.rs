//! Tests for milestone M6 of the mod manager: the mods of test play in kjk
//! Studio, and the way from Studio to the launcher.

use std::collections::BTreeMap;
use std::path::PathBuf;

use studio_core::launch::{self, build_test_profile, layer_of, read_base_profile};
use studio_core::{Project, TestPlayMode};
use vfs::Game;
use vfs::profile::Profile;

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
    let needs = launch::find_required_mods(&project.requires_mods, &[temp.0.join("mods")]);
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
    assert_eq!(layer_of(&base, "my-mod"), None, "the mod is off there");
    assert_eq!(layer_of(&base, "alpha").as_deref(), Some("alpha"));
    let after = std::fs::read_to_string(&file).expect("the player's profile");
    assert_eq!(after, text, "test play changes no profile");

    project.test_play = mine();
    let mut other = base.clone();
    other.game = Game::Kotor2;
    for (profile, says) in [(None, "Play menu"), (Some(&other), "targets")] {
        let why = build_test_profile(&project, profile, &needs).expect_err("no profile");
        assert!(why.contains(says), "{why}");
    }
    let why = build_test_profile(&project, Some(&base), &BTreeMap::<String, PathBuf>::new());
    assert!(why.expect_err("gamma is missing").contains("gamma"));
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
    use std::path::Path;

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
        assert!(log.contains("Studio cannot find the kjk Launcher"), "{log}");
        let want = "--mods --game tsl --profile default-tsl";
        assert_eq!(at_start(&[("KJK_LAUNCHER", &program.kjk)]), [want]);
        // The launcher writes its place into a file too.
        let file = json!({ "path": program.kjk }).to_string();
        std::fs::write(root.join("launcher.json"), file).expect("writes the file");
        assert_eq!(at_start(&[("KJK_LAUNCHER", &nowhere)]), [want, want]);
        assert_eq!(at_start(&[]), [want, want, want]);
    }
}
