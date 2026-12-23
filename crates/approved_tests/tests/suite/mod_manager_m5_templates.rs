//! Tests for milestone M5 of the mod manager: the templates of `kjk mod new`,
//! and what happens to a new mod in My mods.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use kjk::mod_making::{NewAnswer, NewWish, Who, new_mod};
use kjk::mod_templates::{self, ModTemplate, NewMod, NewlyMade, TEMPLATE_FILE};
use kjk::model_numbers::Taken;
use mod_manager::access::{self, Change};
use mod_manager::{Caller, ErrorCode, ModCommand, query};
use record::ModManifest;
use vfs::Game;

use crate::mod_manager_m1::{Kjk, Temp, add, kjk};
use crate::mod_manager_m5_content::warnings;

/// A name with signs that a TOML file must write in another way.
const NAME: &str = r#"Revan "Reborn" \ 2"#;

fn make(dir: &Path, template: ModTemplate, game: Game, taken: &Taken) -> NewlyMade {
    let new = NewMod {
        dir,
        template,
        game: game.key(),
        id: None,
        name: Some(NAME),
        author: "Test \"AI\"",
        in_my_mods: false,
    };
    mod_templates::make(&new, &|_, _| taken.clone()).expect("makes the mod")
}

/// Every template makes a mod for each game that it supports, and a strict
/// `kjk mod check` finds nothing to improve in it. The check opens the real
/// game when this computer has it.
#[test]
fn a_new_mod_of_every_template_passes_the_check() {
    let temp = Temp::new("templates");
    let here = kjk_game::discover();
    for template in ModTemplate::all() {
        for game in [Game::Kotor1, Game::Kotor2, Game::JediAcademy] {
            let what = format!("{} for {}", template.as_str(), game.key());
            let dir = temp.0.join(format!("{}-{}", game.key(), template.as_str()));
            if !template.supports(game) {
                let refused = mod_templates::make(
                    &NewMod {
                        dir: &dir,
                        template: *template,
                        game: game.key(),
                        id: None,
                        name: None,
                        author: "You",
                        in_my_mods: false,
                    },
                    &|_, _| Taken::default(),
                );
                let why = refused.expect_err(&what);
                assert!(why.contains("not supported for Jedi Academy"), "{why}");
                assert!(!dir.exists(), "{what}");
                continue;
            }
            let made = make(&dir, *template, game, &Taken::default());
            assert!(made.files.contains(&"README.md".to_string()), "{what}");
            for file in &made.files {
                let bytes = fs::read(dir.join(file)).expect("a file of the mod");
                let Ok(text) = String::from_utf8(bytes) else {
                    continue;
                };
                assert!(!text.contains("{{"), "{what}: {file} has an open place");
            }
            let manifest = ModManifest::from_file(&dir.join("mod.toml")).expect("a manifest");
            assert_eq!((manifest.name.as_str(), manifest.game), (NAME, game));
            let note = fs::read_to_string(dir.join(TEMPLATE_FILE)).expect("the template's name");
            assert_eq!(note, format!("template = \"{}\"\n", template.as_str()));
            if !made.files.iter().any(|file| file == "mod.toml") {
                panic!("{what}: no mod.toml");
            }
            let (found, strict) = warnings(&dir, &here, None);
            assert!(strict && found.is_empty(), "{what}: {found:?}");
        }
    }
}

/// The starts of the names of the games' models, pictures, sounds and items.
const GAME_NAMES: [&str; 10] = [
    "p_", "po_", "plc_", "n_", "w_", "iw_", "ia_", "g_", "c_", "mus_",
];

/// A README names only models, pictures and music that its game has, and only
/// commands that work for its game. The names are compared with the real game
/// when this computer has it.
#[test]
fn a_readme_says_what_is_true_for_its_game() {
    let temp = Temp::new("template-readmes");
    let here = kjk_game::discover();
    for game in [Game::Kotor1, Game::Kotor2, Game::JediAcademy] {
        let install = here
            .get(game)
            .filter(|_| game != Game::JediAcademy)
            .map(|_| kjk_game::installs::open(&here, game).expect("the game opens"));
        let resolver = install
            .as_ref()
            .map(|install| install.base().expect("the game's files"));
        let names: Option<BTreeSet<&str>> =
            resolver.map(|files| files.all().into_keys().map(|(name, _)| &name[..]).collect());
        let templates = ModTemplate::all().iter();
        for template in templates.filter(|template| template.supports(game)) {
            let what = format!("{} for {}", template.as_str(), game.key());
            let dir = temp.0.join(format!("{}-{}", game.key(), template.as_str()));
            let made = make(&dir, *template, game, &Taken::default());
            let readme = fs::read_to_string(dir.join("README.md")).expect("a README");
            let tries = readme.contains("kjk mod try .");
            assert!(!tries || game != Game::JediAcademy, "{what}");
            let words = readme.split('`').skip(1).step_by(2);
            let named = words.filter(|word| {
                let plain = |c: char| c.is_ascii_alphanumeric() || c == '_';
                GAME_NAMES.iter().any(|start| word.starts_with(start))
                    && word.chars().all(plain)
                    && !word.ends_with('_')
                    && !made.files.iter().any(|file| file.contains(word))
            });
            for name in named {
                let known = names.as_ref().zip(resolver).is_none_or(|(names, files)| {
                    names.contains(name) || files.music(name).is_some()
                });
                assert!(known, "{what}: {name}");
            }
        }
    }
}

/// The game's names of files have at most 16 characters. The names in a new
/// mod stay below that, whatever its ID is, and they are not the names of
/// files that exist already.
#[test]
fn the_names_in_a_new_mod_are_short_and_free() {
    let temp = Temp::new("template-names");
    let game = Game::Kotor2;
    let mut taken = Taken::default();
    taken.note("quest", kjk::model_numbers::Owner::Game);
    let ids = [
        "kylo",
        "quest",
        "the-lightsaber-of-kylo-ren",
        "9",
        "a--b",
        "x.y",
    ];
    let templates = ModTemplate::all().iter();
    for template in templates.filter(|template| template.supports(game)) {
        for id in ids {
            let dir = temp.0.join(template.as_str()).join(id);
            let made = make(&dir, *template, game, &taken);
            let game_files = made.files.iter().filter(|file| {
                let folder = file.split_once('/').map(|(folder, _)| folder);
                folder.is_some_and(|folder| {
                    ["models", "textures", "override", "streammusic"].contains(&folder)
                })
            });
            for file in game_files {
                let name = file.rsplit_once('/').map_or(&file[..], |(_, name)| name);
                let stem = name.split_once('.').map_or(name, |(stem, _)| stem);
                assert!(
                    (1..=16).contains(&stem.len()),
                    "{} {id}: {file}",
                    template.as_str()
                );
                assert_ne!(stem, "quest", "{file}");
            }
            if let Some(item) = &made.item {
                assert_ne!(item, "quest");
                assert_eq!(item == id, id == "kylo" || id == "9", "{id}: {item}");
            }
        }
    }
}

fn wish(dir: impl Into<std::path::PathBuf>) -> NewWish {
    NewWish {
        dir: dir.into(),
        template: ModTemplate::Rules,
        game: "tsl".into(),
        id: None,
        name: None,
        add: true,
        profile: None,
        expect_rev: None,
        dry_run: false,
    }
}

pub(crate) fn who(actor: &str, caller: Caller) -> Who {
    Who {
        actor: actor.into(),
        caller,
        session: None,
    }
}

fn person() -> Who {
    who("You", Caller::Person)
}

fn made(kjk: &Kjk, wish: &NewWish, who: &Who) -> mod_manager::Result<NewAnswer> {
    new_mod(&kjk.service, wish, who)
}

/// A new mod in My mods is the last one in the active profile, and it is on.
/// That is one revision. Undo takes the mod out of the profile and leaves its
/// folder alone. The profile uses the folder itself, so the library stays
/// empty.
#[test]
fn a_new_mod_is_on_at_once() {
    let kjk = kjk("new-mod");
    kjk.add("alpha");
    let library = kjk.library_len();
    let answer = made(&kjk, &wish("mine"), &person()).expect("makes the mod");
    let folder = kjk.paths().projects.join("mine");
    assert_eq!(answer.made.path, folder);
    assert_eq!(answer.added.as_ref().map(|reply| reply.rev), Some(2));
    let want = [("alpha".to_string(), true), ("mine".to_string(), true)];
    assert_eq!(kjk.mods(), want);
    assert_eq!(kjk.library_len(), library);
    let profile = kjk.profile();
    let layer = profile.layers.last().expect("the new mod");
    let path = layer.path.as_ref().expect("a folder");
    let uses = fs::canonicalize(kjk.paths().profiles().join(path)).expect("the folder");
    assert_eq!(uses, fs::canonicalize(&folder).expect("the folder"));

    kjk.run(vec![ModCommand::Undo]);
    assert_eq!(kjk.mods(), want[..1]);
    assert!(folder.join("rules/balance.toml").is_file());

    // An AI adds it again by its name, and so does a person.
    for (person, name) in [(true, "mine"), (false, "mine")] {
        access::change(
            kjk.paths(),
            Change::Mode(access::Mode::Allow),
            Caller::Person,
        )
        .expect("allows changes");
        kjk.send(vec![add(name)], person, None)
            .expect("adds the mod");
        assert_eq!(kjk.mods(), want);
        kjk.run(vec![ModCommand::Undo]);
    }

    // Without the profile nothing but the folder changes.
    let mut alone = wish("alone");
    alone.add = false;
    let answer = made(&kjk, &alone, &person()).expect("makes the mod");
    assert!(answer.added.is_none());
    assert_eq!(kjk.mods(), want[..1]);
    assert!(kjk.paths().projects.join("alone/mod.toml").is_file());

    // A folder elsewhere is in no profile.
    let elsewhere = kjk.temp.0.join("elsewhere");
    let answer = made(&kjk, &wish(&elsewhere), &person()).expect("makes the mod");
    assert!(answer.added.is_none() && answer.note.is_some());
    assert_eq!(kjk.mods(), want[..1]);
}

/// The access modes and the lock of a profile stop a new mod in the same way
/// as they stop `add`, and then nothing is left of the mod.
#[test]
fn a_new_mod_follows_the_limits_of_the_player() {
    let ai = || who("Claude", Caller::Ai);
    let kjk = kjk("new-mod-limits");
    let folder = |name: &str| kjk.paths().projects.join(name);
    let mode = |mode| {
        access::change(kjk.paths(), Change::Mode(mode), Caller::Person).expect("changes the mode");
    };

    mode(access::Mode::Off);
    let refused = made(&kjk, &wish("off"), &ai()).expect_err("AI access is off");
    assert_eq!(refused.code, ErrorCode::AccessDisabled);
    assert!(!folder("off").exists());

    mode(access::Mode::Ask);
    let answer = made(&kjk, &wish("ask"), &ai()).expect("makes the mod");
    let added = answer.added.expect("an answer about the profile");
    assert!(added.pending.is_some() && !added.changed);
    assert!(kjk.mods().is_empty() && folder("ask/mod.toml").is_file());
    // The player approves it later, although the AI has changed the files.
    fs::write(folder("ask/README.md"), "changed").expect("writes a file");
    let plan = added.pending.expect("a plan").plan_id;
    kjk.service
        .approve(&plan, Caller::Person, &mut |_| {})
        .expect("approves the plan");
    assert_eq!(kjk.mods(), [("ask".to_string(), true)]);

    mode(access::Mode::Allow);
    // An AI may name a mod in kjk's mods folder, but it may not write there.
    for outside in [
        kjk.temp.0.join("outside"),
        kjk.paths().mods().join("inside"),
    ] {
        let refused = made(&kjk, &wish(&outside), &ai()).expect_err("outside the AI's folders");
        assert_eq!(refused.code, ErrorCode::PathDenied);
        assert!(!outside.exists());
    }

    kjk.run(vec![ModCommand::Lock { on: true }]);
    let refused = made(&kjk, &wish("locked"), &ai()).expect_err("the profile is locked");
    assert_eq!(refused.code, ErrorCode::ProfileLocked);
    assert!(!folder("locked").exists());
    let mut alone = wish("locked");
    alone.add = false;
    made(&kjk, &alone, &ai()).expect("makes the mod without the profile");
    assert!(folder("locked/mod.toml").is_file());
    assert_eq!(
        query::library(kjk.paths(), false)
            .expect("the library")
            .len(),
        0
    );
}

/// kjk writes a new mod only to a new or an empty folder. When the profile
/// cannot get the mod, a folder that was there before stays.
#[test]
fn a_new_mod_replaces_no_file() {
    let kjk = kjk("new-mod-full");
    let folder = |name: &str| kjk.paths().projects.join(name);
    made(&kjk, &wish("mine"), &person()).expect("makes the mod");
    fs::write(folder("mine/README.md"), "my notes").expect("writes a file");
    let refused = made(&kjk, &wish("mine"), &person()).expect_err("the folder is full");
    assert!(refused.message.contains("already contains files"));
    let notes = fs::read_to_string(folder("mine/README.md")).expect("the file");
    assert_eq!(notes, "my notes");

    fs::create_dir(folder("empty")).expect("makes a folder");
    kjk.run(vec![ModCommand::Lock { on: true }]);
    let ai = who("Claude", Caller::Ai);
    made(&kjk, &wish("empty"), &ai).expect_err("the profile is locked");
    let left = fs::read_dir(folder("empty")).expect("the folder").count();
    assert_eq!(left, 0);
}

/// `mod.toml` names who made the mod, and it says that the mod may not be
/// passed on until its maker allows it.
#[test]
fn a_new_mod_names_its_maker() {
    let kjk = kjk("new-mod-maker");
    access::change(
        kjk.paths(),
        Change::Mode(access::Mode::Allow),
        Caller::Person,
    )
    .expect("allows changes");
    for (n, (who, author)) in [
        (person(), "You"),
        (who("Claude", Caller::Ai), "Claude"),
        (who("Command line", Caller::Ai), "An AI"),
        (who("Command line", Caller::Person), "Command line"),
    ]
    .into_iter()
    .enumerate()
    {
        let answer = made(&kjk, &wish(format!("mod-{n}")), &who).expect("makes the mod");
        let text = fs::read_to_string(answer.made.path.join("mod.toml")).expect("a manifest");
        let manifest = ModManifest::from_toml(&text).expect("reads the manifest");
        assert_eq!(manifest.authors, [author]);
        assert!(!manifest.redistributable, "{text}");
    }
}
