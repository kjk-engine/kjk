//! Tests for milestone M5 of the mod manager: the templates of `kjk mod new`,
//! and what happens to a new mod in My mods.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use kjk::mod_making::{NewAnswer, NewWish, Who, new_mod};
use kjk::mod_templates::{self, ModTemplate, NewMod, NewlyMade, TEMPLATE_FILE, TemplateKind};
use kjk::model_numbers::Taken;
use mod_manager::access::{self, Change};
use mod_manager::bus::unnamed;
use mod_manager::{Caller, ErrorCode, ModCommand, query};
use record::ModManifest;
use vfs::Game;

use crate::mod_manager_m1::{Kjk, Temp, add, kjk};
use crate::mod_manager_m5_content::warnings;

/// A name with signs that a TOML file must write in another way.
const NAME: &str = r#"Revan "Reborn" \ 2"#;

/// A template, and which of its kinds of mods to make.
pub(crate) type Kind = (ModTemplate, Option<TemplateKind>);

/// What a message and a folder call a new mod.
fn called((template, kind): Kind, game: Game) -> String {
    let kind = kind.map_or("usual", TemplateKind::as_str);
    format!("{}-{kind}-{}", template.as_str(), game.key())
}

/// A new mod in `dir` that kjk names itself.
pub(crate) fn plain(dir: &Path, (template, kind): Kind, game: Game) -> NewMod<'_> {
    NewMod {
        dir,
        template,
        kind,
        game: game.key(),
        id: None,
        name: None,
        author: "You",
        in_my_mods: false,
    }
}

fn make(dir: &Path, kind: Kind, game: Game, taken: &Taken) -> NewlyMade {
    let new = NewMod {
        name: Some(NAME),
        author: "Test \"AI\"",
        ..plain(dir, kind, game)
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
    for (template, kind) in ModTemplate::every() {
        for game in [Game::Kotor1, Game::Kotor2, Game::JediAcademy] {
            let what = called((template, kind), game);
            let dir = temp.0.join(&what);
            if !template.supports(game) {
                let new = plain(&dir, (template, kind), game);
                let refused = mod_templates::make(&new, &|_, _| Taken::default());
                let why = refused.expect_err(&what);
                assert!(why.contains("not supported for Jedi Academy"), "{why}");
                assert!(!dir.exists(), "{what}");
                continue;
            }
            let made = make(&dir, (template, kind), game, &Taken::default());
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

/// Only some of the templates have kinds. A wrong kind is refused
/// before kjk writes anything, and the message has the kinds of the template.
#[test]
fn a_template_refuses_the_kind_of_another() {
    let temp = Temp::new("wrong-kinds");
    let every = ModTemplate::every();
    let has_kinds = |template| {
        every
            .iter()
            .any(|(one, kind)| *one == template && kind.is_some())
    };
    for template in ModTemplate::all() {
        for kind in TemplateKind::all() {
            let (one, game) = ((*template, Some(*kind)), Game::Kotor2);
            let what = called(one, game);
            let dir = temp.0.join(&what);
            let made = mod_templates::make(&plain(&dir, one, game), &|_, _| Taken::default());
            if every.contains(&one) {
                assert_eq!(made.expect(&what).kind, Some(kind.as_str()), "{what}");
                continue;
            }
            let why = made.expect_err(&what);
            let words = if has_kinds(*template) {
                "Its kinds are"
            } else {
                "has no kinds"
            };
            assert!(why.contains(words), "{what}: {why}");
            assert!(!dir.exists(), "{what}");
        }
    }
}

/// The first block of code of the kind `kind` in the Markdown `text`.
fn block<'a>(text: &'a str, kind: &str) -> &'a str {
    let (_, after) = (text.split_once(&format!("```{kind}\n"))).expect("a block of code");
    after.split_once("```").expect("the end of the block").0
}

/// The README of a new Force power has an example with two effects. The mod
/// passes a strict `kjk mod check` after the four changes that the README
/// names. The check compiles the script.
#[test]
fn the_example_with_two_effects_passes_the_check() {
    let temp = Temp::new("two-effects");
    let here = kjk_game::discover();
    for game in [Game::Kotor1, Game::Kotor2] {
        let dir = temp.0.join(game.key());
        let new = (ModTemplate::Records, None);
        let made = make(&dir, new, game, &Taken::default());
        let base = made.id.replace('-', "_");
        let read = |file: &str| fs::read_to_string(dir.join(file)).expect("a file of the mod");
        let change = |file: &str, from: &str, to: &str| {
            let text = read(file);
            assert_eq!(text.matches(from).count(), 1, "{file}: {from}");
            fs::write(dir.join(file), text.replace(from, to)).expect("writes the file");
        };
        let readme = read("README.md");
        let script = dir.join(format!("override/{base}_hit.nss"));
        assert!(readme.contains(&format!("`override/{base}_hit.nss`")));
        fs::create_dir_all(dir.join("override")).expect("makes the folder");
        fs::write(&script, block(&readme, "nss")).expect("writes the script");
        let fields = "[records.fields]\n";
        let named = format!("{fields}{}", block(&readme, "toml"));
        change("records/power.rec.toml", fields, &named);
        change("powers/power.toml", "\"lightning\"\n", "\"push\"\n");
        change(
            "mod.toml",
            "[capabilities]\n",
            "[capabilities]\nassets = true\n",
        );
        let (found, strict) = warnings(&dir, &here, None);
        assert!(strict && found.is_empty(), "{game:?}: {found:?}");
    }
}

/// The starts of the names of the games' models, pictures, sounds and items.
const GAME_NAMES: [&str; 14] = [
    "p_",
    "po_",
    "plc_",
    "n_",
    "w_",
    "iw_",
    "ia_",
    "g_",
    "c_",
    "mus_",
    "uibit_",
    "pnl_",
    "iweap_",
    "iforearm_",
];

/// A README names only models, pictures and music that its game has, and only
/// commands that work for its game. The names are compared with the real game
/// when this computer has it. The menus of KOTOR have pictures of KOTOR II.
#[test]
fn a_readme_says_what_is_true_for_its_game() {
    let temp = Temp::new("template-readmes");
    let here = kjk_game::discover();
    let open = |game| {
        (here.get(game).filter(|_| game != Game::JediAcademy))
            .map(|_| kjk_game::installs::open(&here, game).expect("the game opens"))
    };
    let menus = open(Game::Kotor2);
    let menus = (menus.as_ref()).map(|install| install.base().expect("the game's files"));
    for game in [Game::Kotor1, Game::Kotor2, Game::JediAcademy] {
        let install = open(game);
        let resolver = install
            .as_ref()
            .map(|install| install.base().expect("the game's files"));
        let names: Option<BTreeSet<&str>> =
            resolver.map(|files| files.all().into_keys().map(|(name, _)| &name[..]).collect());
        let every = ModTemplate::every().into_iter();
        for new in every.filter(|(template, _)| template.supports(game)) {
            let what = called(new, game);
            let dir = temp.0.join(&what);
            let made = make(&dir, new, game, &Taken::default());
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
                if ["uibit_", "pnl_"]
                    .iter()
                    .any(|start| name.starts_with(start))
                {
                    let known = menus
                        .is_none_or(|files| files.find(name, fmt_odyssey::ResType::TPC).is_some());
                    assert!(known, "{what}: {name}");
                    continue;
                }
                let known = names.as_ref().zip(resolver).is_none_or(|(names, files)| {
                    names.contains(name) || files.music(name).is_some()
                });
                assert!(known, "{what}: {name}");
            }
        }
    }
}

/// A new mod for the menus changes every colour that its README names, in each
/// place from which the menus of its game take their colours.
#[test]
fn a_new_menu_mod_changes_every_colour() {
    let temp = Temp::new("template-menus");
    let stock = ui::tokens::UiTokens::embedded();
    for game in [Game::Kotor1, Game::Kotor2] {
        let dir = temp.0.join(game.key());
        make(&dir, (ModTemplate::Ui, None), game, &Taken::default());
        let text = fs::read_to_string(dir.join("ui/tokens.json")).expect("the colours");
        let mut tokens = stock.as_ref().clone();
        (tokens.apply_override_json("ours", &text, &mut Default::default(), &mut Vec::new()))
            .expect("reads the colours");
        let of = |tokens: &ui::tokens::UiTokens| match game {
            Game::Kotor1 => vec![tokens.k1],
            _ => vec![tokens.tsl, tokens.tsl_layout, tokens.tsl_engine],
        };
        for (at, (before, after)) in of(stock).into_iter().zip(of(&tokens)).enumerate() {
            let colours = |of: ui::paint::Palette| [of.base, of.hilight, of.disabled];
            for (old, new) in colours(before).into_iter().zip(colours(after)) {
                assert_ne!(old, new, "{game:?} {at}");
                if game == Game::Kotor2 {
                    assert_eq!(ui::skin::mod_colour(&tokens, old), new);
                }
            }
            assert!(at > 0 || before.panel != after.panel, "{game:?}");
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
    for new in ModTemplate::every() {
        for id in ids {
            let what = called(new, game);
            let dir = temp.0.join(&what).join(id);
            let made = make(&dir, new, game, &taken);
            let game_files = made.files.iter().filter(|file| {
                let folder = file.split_once('/').map(|(folder, _)| folder);
                folder.is_some_and(|folder| {
                    ["models", "textures", "override", "streammusic"].contains(&folder)
                })
            });
            for file in game_files {
                let name = file.rsplit_once('/').map_or(&file[..], |(_, name)| name);
                let stem = name.split_once('.').map_or(name, |(stem, _)| stem);
                assert!((1..=16).contains(&stem.len()), "{what} {id}: {file}");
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
        kind: None,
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

/// `mod.toml` names who made the mod, and the history has the same name for the
/// change. The mod may not be passed on until its maker allows it.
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
        // An AI coding tool and a person who say no name in a terminal.
        (who(unnamed(true), Caller::Ai), "An AI"),
        (who(unnamed(false), Caller::Person), "Command line"),
        (who(unnamed(false), Caller::Ai), "Command line"),
    ]
    .into_iter()
    .enumerate()
    {
        let answer = made(&kjk, &wish(format!("mod-{n}")), &who).expect("makes the mod");
        let text = fs::read_to_string(answer.made.path.join("mod.toml")).expect("a manifest");
        let manifest = ModManifest::from_toml(&text).expect("reads the manifest");
        assert_eq!(manifest.authors, [author]);
        let history = query::history(kjk.paths(), 1).expect("reads the history");
        assert_eq!(history[0].actor, author);
        assert!(!manifest.redistributable, "{text}");
    }
}
