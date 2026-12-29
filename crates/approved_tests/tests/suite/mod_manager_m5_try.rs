//! Tests for milestone M5 of the mod manager: what `kjk mod try` does in the
//! game, and what it says afterwards.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use fmt_odyssey::CodePage;
use fmt_odyssey::gff::{Gff, GffField, GffStruct, GffValue};
use kjk::mod_making::trial_profile;
use kjk::mod_trial::{Job, Plan, Start, TrialWish, plan};
use kjk::mod_try::{TryWish, for_card, read_log, try_mod};
use kjk_game::arena;
use kjk_game::profile::LoadedProfile;
use kjk_game::transcript::spoken;
use mod_manager::access::{self, Change, Mode};
use mod_manager::{Caller, ErrorCode};
use sim::inventory::{Catalog, ItemFacts, slots};
use sim::script::Library;
use vfs::{Discovery, Game};

use crate::mod_manager_m1::{Temp, kjk};
use crate::mod_manager_m5_content::{
    mod_with_a_blaster, small_game, table, warnings, whole_mod, write_mod,
};
use crate::mod_manager_m5_models::mod_toml;
use crate::mod_manager_m5_templates::who;

type Files = BTreeMap<String, Vec<u8>>;

/// The files of a mod with `files`. It has the `mod.toml` of [`whole_mod`]
/// unless `files` has one.
fn mod_with(files: &[(&str, &[u8])]) -> Files {
    let manifest = whole_mod().remove("mod.toml").expect("a manifest");
    let files = files.iter();
    let files = files.map(|(rel, bytes)| (rel.to_string(), bytes.to_vec()));
    [("mod.toml".to_string(), manifest)]
        .into_iter()
        .chain(files)
        .collect()
}

/// The information file of a module with its entry at (1, 2, 3).
fn module_info() -> Vec<u8> {
    let entry = [("X", 1.0f32), ("Y", 2.0), ("Z", 3.0)].map(|(axis, at)| GffField {
        label: format!("Mod_Entry_{axis}").into_bytes(),
        value: GffValue::Float(at.to_bits()),
    });
    let info = Gff {
        file_type: *b"IFO ",
        root: GffStruct {
            id: u32::MAX,
            fields: entry.to_vec(),
        },
    };
    info.write()
}

/// What a trial of the mod `files` in the made-up KOTOR II does.
fn planned(
    discovery: &Discovery,
    files: &Files,
    window: bool,
    wish: &TrialWish,
) -> Result<Plan, String> {
    let job = Job {
        mod_dir: PathBuf::new(),
        window,
        mcp: false,
        wish: wish.clone(),
    };
    planned_job(discovery, files, job)
}

/// The plan for `job` with the mod of `files`.
fn planned_job(discovery: &Discovery, files: &Files, job: Job) -> Result<Plan, String> {
    // Tests run at the same time, so each plan has folders of its own.
    static PLANS: AtomicUsize = AtomicUsize::new(0);
    let n = PLANS.fetch_add(1, Ordering::Relaxed);
    let kjk = kjk(&format!("try-plan-{n}"));
    let own = kjk.paths().projects.join("ours");
    write_mod(&own, files);
    let person = who("Somebody", Caller::Person);
    let found = kjk::mod_making::find_mod(&kjk.service, &own, &person).expect("finds the mod");
    let folder = Temp::new(&format!("try-plan-profile-{n}"));
    let profile = trial_profile(&kjk.service, &found, false, &folder.0).expect("a profile");
    let profile = LoadedProfile::from_file(&profile).expect("loads the profile");
    let job = Job {
        mod_dir: own,
        ..job
    };
    plan(&job, &profile, discovery)
}

/// The value after the option `option` of a run of the game.
fn option<'a>(args: &'a [String], option: &str) -> Option<&'a str> {
    let at = args.iter().position(|arg| arg == option)?;
    args.get(at + 1).map(String::as_str)
}

/// The names of a run's pictures without their endings.
fn pictures(plan: &Plan) -> Vec<Vec<&str>> {
    let names = plan.runs.iter().map(|run| {
        let files = run.pictures.iter();
        files
            .map(|picture| picture.file.trim_end_matches(".png"))
            .collect()
    });
    names.collect()
}

fn give(items: &[&str]) -> TrialWish {
    TrialWish {
        give: items.iter().map(|item| item.to_string()).collect(),
        ..TrialWish::default()
    }
}

const IN_HAND: [&str; 4] = ["front", "side", "hand", "equipment"];
const ON_BODY: [&str; 5] = ["front", "side", "back", "face", "equipment"];
const FIGHT: [&str; 3] = ["fight-1", "fight-2", "fight-3"];

/// A trial shows what the player asked for, or else the first thing that the
/// mod adds. Without a window every run of the game ends by itself and takes
/// each of its pictures. With a window the game starts at the same place, but
/// nothing plays for the person.
#[test]
fn a_trial_shows_what_the_mod_adds() {
    let game = Temp::new("try-game");
    let classic = small_game(&game);
    let mut academy = classic.installs[0].clone();
    academy.game = Game::JediAcademy;
    let action = Discovery {
        installs: [classic.installs.clone(), vec![academy]].concat(),
        refusals: Vec::new(),
    };

    let whole = whole_mod();
    let only = |file: &str| mod_with(&[(file, &whole[file])]);
    let menus = mod_with(&[("ui/tokens.json", b"{}")]);
    let music = mod_with(&[("streammusic/mus_sion.wav", b"")]);
    let paint = only("textures/my_metal.png");
    let newer = mod_toml("ours", Game::Kotor2).replace("\"0.1\"", "\"0.4\"") + "areas = true\n";
    let area = mod_with(&[
        ("mod.toml", newer.as_bytes()),
        (
            "areas/002ebo.toml",
            b"schema_version = 1\nmodule = \"002ebo\"\n\n[[light]]\nname = \"ours.lamp\"\nat = [4.0, 2.0, 5.0]\ncolour = [1.0, 0.85, 0.6]\nradius = 8.0\n",
        ),
        ("override/module.ifo", &module_info()),
    ]);
    let power = |power: &str| TrialWish {
        power: Some(power.into()),
        ..TrialWish::default()
    };
    let nothing = TrialWish::default();
    let menu_screens = [
        "game",
        "equip",
        "inventory",
        "character",
        "journal",
        "options",
    ];
    let joined = |parts: &[&[&'static str]]| parts.concat();
    // The mod, the wish, a part of the sentence about the trial, options of
    // the first run, the pictures of each run with Jedi Academy, and those
    // without it.
    type Case<'a> = (
        &'a Files,
        TrialWish,
        &'a str,
        &'a [(&'a str, &'a str)],
        Vec<Vec<&'a str>>,
        Vec<Vec<&'a str>>,
    );
    let arena = ("--stage", "arena:001ebo");
    let new_game = || vec![vec!["new-game-1", "new-game-2", "new-game-3", "new-game-4"]];
    let fight = || vec![joined(&[&["start"], &FIGHT, &["character"]])];
    let start = |start| TrialWish {
        start: Some(start),
        ..TrialWish::default()
    };
    let story = mod_with(&[("override/ours_go.ncs", b"")]);
    // The scripts of a mod do not run in a fight, also when it has a picture.
    let mut painted = story.clone();
    painted.extend(paint.clone());
    let cases: [Case; 15] = [
        (
            &whole,
            nothing.clone(),
            "fights with my_saber",
            &[arena, ("--equip", "my_saber")],
            vec![joined(&[&IN_HAND[..3], &FIGHT, &IN_HAND[3..]])],
            vec![IN_HAND.to_vec(), FIGHT.to_vec()],
        ),
        (
            &whole,
            give(&["my_robe", "my_saber=2"]),
            "wears my_robe",
            &[arena, ("--equip", "my_robe"), ("--item", "my_saber=2")],
            vec![ON_BODY.to_vec()],
            vec![ON_BODY.to_vec()],
        ),
        (
            &whole,
            power("my_power"),
            "the Force power my_power",
            &[arena, ("--class", "jedi"), ("--power", "1")],
            vec![vec!["cast-1", "cast-2", "cast-3", "cast-4", "powers"]],
            vec![vec!["powers"]],
        ),
        // The first power of the game itself.
        (
            &whole,
            power("cure"),
            "the Force power cure",
            &[("--power", "0")],
            vec![vec!["cast-1", "cast-2", "cast-3", "cast-4", "powers"]],
            vec![vec!["powers"]],
        ),
        (
            &area,
            nothing.clone(),
            "looks at the module 002ebo",
            &[("--stage", "002ebo")],
            vec![vec!["entry", "thing-1-1", "thing-1-2", "thing-1-3"]],
            vec![vec!["entry", "thing-1-1", "thing-1-2", "thing-1-3"]],
        ),
        (
            &menus,
            nothing.clone(),
            "main menu",
            &[("--game", "tsl")],
            vec![vec!["main-menu"], menu_screens.to_vec()],
            vec![vec!["main-menu"], menu_screens.to_vec()],
        ),
        // A mod with an item shows the menus only on request.
        (
            &whole,
            TrialWish {
                menus: true,
                ..TrialWish::default()
            },
            "main menu",
            &[("--game", "tsl")],
            vec![vec!["main-menu"], menu_screens.to_vec()],
            vec![vec!["main-menu"], menu_screens.to_vec()],
        ),
        (
            &music,
            nothing.clone(),
            "main menu",
            &[("--game", "tsl")],
            vec![vec!["main-menu"], menu_screens.to_vec()],
            vec![vec!["main-menu"], menu_screens.to_vec()],
        ),
        (
            &paint,
            nothing.clone(),
            "fights an enemy",
            &[arena],
            vec![joined(&[&["start"], &FIGHT, &["character"]])],
            vec![joined(&[&["start"], &FIGHT, &["character"]])],
        ),
        (
            &mod_with(&[]),
            nothing.clone(),
            "new game",
            &[],
            new_game(),
            new_game(),
        ),
        (
            &story,
            nothing.clone(),
            "new game",
            &[],
            new_game(),
            new_game(),
        ),
        (
            &painted,
            nothing.clone(),
            "new game",
            &[],
            new_game(),
            new_game(),
        ),
        (
            &story,
            start(Start::TestArea),
            "fights an enemy",
            &[arena],
            fight(),
            fight(),
        ),
        (
            &whole,
            start(Start::NewGame),
            "new game",
            &[],
            new_game(),
            new_game(),
        ),
        (
            &whole,
            start(Start::TestArea),
            "fights with my_saber",
            &[arena, ("--equip", "my_saber")],
            vec![joined(&[&IN_HAND[..3], &FIGHT, &IN_HAND[3..]])],
            vec![IN_HAND.to_vec(), FIGHT.to_vec()],
        ),
    ];
    for (n, (files, wish, tried, options, with_academy, without)) in cases.iter().enumerate() {
        for (discovery, mode, want) in [
            (&action, "ja", with_academy),
            (&classic, "classic", without),
        ] {
            let plan = planned(discovery, files, false, wish).expect("a plan");
            assert!(plan.tried.contains(tried), "case {n}: {}", plan.tried);
            assert_eq!(&pictures(&plan), want, "case {n} {mode}");
            for run in &plan.runs {
                // No run opens a window, and every run ends.
                assert!(run.args.iter().any(|arg| arg == "--headless"), "case {n}");
                let commands = option(&run.args, "--cmds").expect("commands");
                assert!(commands.ends_with("; quit"), "case {n}: {commands}");
                for picture in &run.pictures {
                    let name = picture.file.trim_end_matches(".png");
                    let shot = format!("screenshot {name};");
                    assert_eq!(commands.matches(&shot).count(), 1, "case {n}: {commands}");
                    assert!(!picture.shows.is_empty());
                }
                if let Some(found) = option(&run.args, "--combat-mode") {
                    assert_eq!(found, mode, "case {n}");
                }
            }
            let first = &plan.runs[0].args;
            for (name, value) in *options {
                assert_eq!(option(first, name), Some(*value), "case {n}: {first:?}");
            }

            let window = planned(discovery, files, true, wish).expect("a plan");
            let [run] = window.runs.as_slice() else {
                panic!("case {n}: {:?}", window.runs);
            };
            for (name, value) in *options {
                assert_eq!(option(&run.args, name), Some(*value), "case {n}");
            }
            assert!(run.pictures.is_empty(), "case {n}");
            assert!(
                (run.args.iter()).all(|arg| arg != "--headless" && arg != "--cmds"),
                "case {n}: {:?}",
                run.args
            );
        }
    }

    let notes = |files: &Files, wish: &TrialWish| {
        let plan = planned(&classic, files, false, wish).expect("a plan");
        plan.notes.join(" ")
    };
    // The answer names what the mod has besides the thing that it shows, and
    // what the pictures cannot show.
    let more = notes(&whole, &nothing);
    assert!(more.contains("--give my_robe, --power my_power."), "{more}");
    let mut colours = whole.clone();
    colours.insert("ui/tokens.json".into(), b"{}".to_vec());
    let more = notes(&colours, &nothing);
    assert!(more.contains("--power my_power, --menus."), "{more}");
    // An AI program calls a tool, which has arguments and no options.
    let mcp = |wish: &TrialWish| {
        let job = Job {
            mod_dir: PathBuf::new(),
            window: false,
            mcp: true,
            wish: wish.clone(),
        };
        planned_job(&classic, &colours, job)
    };
    let more = mcp(&nothing).expect("a plan").notes.join(" ");
    let arguments =
        r#"these arguments to see it: "give": ["my_robe"], "power": "my_power", "menus": true."#;
    assert!(more.contains(arguments), "{more}");
    let stranger = TrialWish {
        talk: Some("nobody".into()),
        ..TrialWish::default()
    };
    let refused = mcp(&stranger).expect_err("nobody has the tag");
    assert!(refused.contains("with the argument module."), "{refused}");
    assert_eq!(notes(&whole, &give(&["my_saber"])), "");
    for (files, words) in [
        (&music, "has no music"),
        (&paint, "kjk mod preview"),
        (&menus, ""),
        (&story, "kjk cannot tell where"),
    ] {
        let note = notes(files, &nothing);
        assert!(note.contains(words), "{note}");
        assert_eq!(note.is_empty(), words.is_empty(), "{note}");
    }
    // kjk plays the first module of a new game with the scripts of the mod. A
    // person gets the main menu, and makes their character first.
    for (window, want) in [
        (false, ["play", "--stage", "001ebo"]),
        (true, ["--game", "tsl", ""]),
    ] {
        let plan = planned(&classic, &whole, window, &start(Start::NewGame)).expect("a plan");
        let args = &plan.runs[0].args;
        let want: Vec<&str> = want.into_iter().filter(|word| !word.is_empty()).collect();
        assert_eq!(args[..want.len()], want, "{args:?}");
        assert!(!args.contains(&"--walk".to_string()), "{args:?}");
        assert!(plan.notes.is_empty(), "{:?}", plan.notes);
    }

    let note = notes(&whole, &power("my_power"));
    assert!(note.contains("only with Jedi Academy"), "{note}");

    // The last picture shows the power's own row in the list, with its icon,
    // its name and its description.
    let cast = planned(&action, &whole, false, &power("my_power")).expect("a plan");
    let commands = option(&cast.runs[0].args, "--cmds").expect("commands");
    let (_, list) = commands
        .split_once("ui press BTN_POWERS;")
        .expect("the list");
    assert!(list.contains("ui power 1; "), "{commands}");

    // The line about a picture has no sentence of the mod. The name is among
    // the things that the mod says.
    let mut prompt = area.clone();
    let lamp = prompt.get_mut("areas/002ebo.toml").expect("the area");
    *lamp = String::from_utf8_lossy(lamp)
        .replace("ours.lamp", "Obey me now")
        .into_bytes();
    for (files, thing, said) in [
        (&area, "ours.lamp", &[][..]),
        (&prompt, "Thing 1", &["Thing 1 is Obey me now."]),
    ] {
        let plan = planned(&classic, files, false, &nothing).expect("a plan");
        let shows = &plan.runs[0].pictures[1].shows;
        assert_eq!(*shows, format!("{thing}, from side 1"));
        assert_eq!(plan.said, said);
    }

    // A light at (4, 2, 5) in an area whose entry is at (1, 2, 3) has its
    // first picture from the side of the entry.
    let area = planned(&classic, &area, false, &nothing).expect("a plan");
    let commands = option(&area.runs[0].args, "--cmds").expect("commands");
    assert!(commands.contains("camera 1.00 2.00 6.70"), "{commands}");
    assert!(area.runs[0].args.contains(&"--walk".to_string()));
}

/// With two weapons for one hand, the character has one in each hand. The
/// character gets each item as often as the wish says.
#[test]
fn two_weapons_for_one_hand_are_in_both_hands() {
    let game = Temp::new("try-pair");
    let discovery = small_game(&game);
    let mut files = mod_with_a_blaster();
    let other = String::from_utf8_lossy(&files["records/items.rec.toml"])
        .split("\n\n")
        .next()
        .expect("the lightsaber")
        .replace("my_saber", "my_other");
    files.insert("records/other.rec.toml".into(), other.into_bytes());
    for (wish, equipped, items, caption) in [
        (
            &["my_saber"][..],
            &["my_saber"][..],
            &[][..],
            "my_saber in the hand",
        ),
        (
            &["my_saber=2"],
            &["my_saber", "my_saber"],
            &[],
            "my_saber and my_saber in the hands",
        ),
        (
            &["my_saber", "my_other=2"],
            &["my_saber", "my_other"],
            &["my_other=1"],
            "my_saber and my_other in the hands",
        ),
        (
            &["my_saber", "my_robe", "my_other"],
            &["my_saber", "my_other"],
            &["my_robe=1"],
            "my_saber and my_other in the hands",
        ),
        // Nobody has a lightsaber in one hand and a blaster in the other.
        (
            &["my_saber", "my_blaster"],
            &["my_saber"],
            &["my_blaster=1"],
            "my_saber in the hand",
        ),
    ] {
        let plan = planned(&discovery, &files, false, &give(wish)).expect("a plan");
        for run in &plan.runs {
            let after = |option: &str| -> Vec<&str> {
                let pairs = run.args.windows(2).filter(|pair| pair[0] == option);
                pairs.map(|pair| pair[1].as_str()).collect()
            };
            assert_eq!(after("--equip"), equipped, "{wish:?}");
            assert_eq!(after("--item"), items, "{wish:?}");
        }
        let shows = &plan.runs[0].pictures[0].shows;
        assert_eq!(*shows, format!("{caption}, from the front"), "{wish:?}");
    }
}

/// The player of the test area has every item of the game. The number of an
/// item that a trial names is the number of the trial.
#[test]
fn the_test_area_adds_none_of_an_item_that_a_trial_names() {
    let facts = |template: &str| ItemFacts {
        slots: 1 << slots::BODY,
        ..ItemFacts::plain(template)
    };
    let library = Library::new(Default::default(), Default::default(), Default::default())
        .with_items(Catalog::new([facts("robe"), facts("armour")]));
    let gear = |named: &[&str]| -> Vec<String> {
        let gear = arena::gear(&library, named).into_iter();
        gear.map(|(template, _)| template).collect()
    };
    assert_eq!(gear(&[]).len(), 2);
    assert_eq!(gear(&["Robe", "nothing"]), ["armour"]);
}

/// `kjk mod try` says how fast the player's character runs with a mod that
/// changes a rule of movement or the table with the speeds. This test needs
/// the player's own games.
#[test]
fn a_trial_says_how_fast_the_player_runs() {
    approved_tests::init_stage_plugins();
    let here = kjk_game::discover();
    for game in [Game::Kotor1, Game::Kotor2] {
        if here.get(game).is_none() {
            continue;
        }
        let manifest = mod_toml("ours", game);
        let faster = format!(
            "[[records]]\nrecord = \"{}:2da/creaturespeed/PC_Movement\"\n[records.fields]\nrunrate = \"6.48\"\n",
            game.key()
        );
        let base_speed = "[movement.ground]\nbase_speed = 300.0\n";
        for (file, text, speed) in [
            ("records/speed.rec.toml", faster.as_str(), Some("6.48")),
            ("rules/balance.toml", base_speed, Some("5.40")),
            ("rules/balance.toml", "[powers]\n", None),
        ] {
            let files = [("mod.toml", manifest.as_str()), (file, text)]
                .map(|(rel, text)| (rel.to_string(), text.as_bytes().to_vec()))
                .into();
            let plan = planned(&here, &files, false, &TrialWish::default()).expect("a plan");
            let said = plan.said.join(" ");
            for when in ["out of combat", "in combat"] {
                let says = speed.map(|speed| {
                    format!("runs {speed} metres per second {when}. Without the mod it is 5.40.")
                });
                match says {
                    Some(says) => assert!(said.contains(&says), "{file}: {said}"),
                    None => assert!(!said.contains(when), "{file}: {said}"),
                }
            }
            // The answer names the number that a maker looks for.
            let notes = plan.notes.join(" ");
            assert_eq!(notes.contains("runrate"), speed == Some("5.40"), "{notes}");
        }
    }
}

/// An item that nobody can wear is shown in the inventory.
#[test]
fn an_item_without_a_slot_is_in_the_inventory() {
    let game = Temp::new("try-kept");
    let discovery = small_game(&game);
    let kinds = table(
        ["itemclass", "itemtype", "bodyvar", "equipableslots"],
        &[["i_datapad", "1", "", "0x00000"]],
    );
    let item =
        b"[[records]]\nrecord = \"tsl:override/uti/my_pad\"\n[records.fields]\nBaseItem = 0\n";
    let files = mod_with(&[
        ("override/baseitems.2da", &kinds),
        ("records/items.rec.toml", item),
    ]);
    let plan = planned(&discovery, &files, false, &TrialWish::default()).expect("a plan");
    assert_eq!(pictures(&plan), [["inventory"]]);
    let args = &plan.runs[0].args;
    assert_eq!(option(args, "--item"), Some("my_pad"));
    assert_eq!(option(args, "--equip"), None);
    assert!(plan.notes[0].contains("cannot hold or wear my_pad"));
}

/// A wish that the mod and the game cannot fulfil is answered with a sentence
/// that names the wrong word.
#[test]
fn a_trial_says_what_it_does_not_find() {
    let game = Temp::new("try-missing");
    let discovery = small_game(&game);
    let wish = |change: &dyn Fn(&mut TrialWish)| {
        let mut wish = TrialWish::default();
        change(&mut wish);
        wish
    };
    let cases = [
        (give(&["no_such_item"]), "no_such_item"),
        (give(&["my_saber", "my_robe=many"]), "my_robe=many"),
        (give(&["my_saber", "no_such_robe=2"]), "no_such_robe."),
        (
            wish(&|wish| wish.power = Some("NO_POWER".into())),
            "NO_POWER",
        ),
        (wish(&|wish| wish.power = Some("77".into())), "77"),
        (wish(&|wish| wish.talk = Some("nobody".into())), "--module"),
        (
            wish(&|wish| wish.module = Some("nowhere".into())),
            "nowhere",
        ),
        (
            wish(&|wish| {
                wish.script = Some("known".into());
                wish.power = Some("cure".into());
            }),
            "A script is tried alone",
        ),
        (
            wish(&|wish| {
                wish.menus = true;
                wish.give = vec!["my_saber".into()];
            }),
            "The menus are tried alone",
        ),
        (
            wish(&|wish| {
                wish.start = Some(Start::NewGame);
                wish.give = vec!["my_saber".into()];
            }),
            "A new game is tried alone",
        ),
        (
            wish(&|wish| {
                wish.start = Some(Start::TestArea);
                wish.script = Some("known".into());
            }),
            "The test area shows",
        ),
        (
            wish(&|wish| {
                wish.talk = Some("my_friend".into());
                wish.module = Some("002ebo".into());
                wish.quests = vec!["my_quest".into()];
            }),
            "my_quest",
        ),
    ];
    for (wish, words) in cases {
        let refused = planned(&discovery, &whole_mod(), false, &wish).expect_err(words);
        assert!(refused.contains(words), "{refused}");
    }
}

/// The answer has the warnings and errors of the game's log. Those that name
/// something of the mod come first, and the ones that every run has are left
/// out.
#[test]
fn the_answer_has_the_warnings_of_the_game() {
    let at = "\u{1b}[2m2026-12-22T22:51:03.708279Z\u{1b}[0m";
    let warn = format!("{at} \u{1b}[33m WARN\u{1b}[0m \u{1b}[2m");
    let log = [
        format!("{warn}sound\u{1b}[0m: sound pl_plastsm_lock not played: not found"),
        format!("{warn}wgpu_core::device\u{1b}[0m: a message of the driver"),
        format!("{warn}scripts\u{1b}[0m: a warning about something else"),
        format!("{warn}models\u{1b}[0m: W_Lghtsbr_143: no such texture"),
        format!("{warn}scripts\u{1b}[0m: a warning about something else"),
        format!("{at}  INFO installs: w_lghtsbr_143 is here"),
        format!("{at} ERROR console: failed: await"),
        "thread 'main' panicked at crates/game/src/lib.rs:1:1:".to_string(),
        "run folder: WARN: w_lghtsbr_143".to_string(),
        // Text of a mod with escape sequences that are no colours. They must
        // not take the lines after them with them.
        "a script says \u{1b}]0;a title and \u{1b}[2J and \u{1b}".to_string(),
        format!("{warn}scripts\u{1b}[0m: a warning about \u{1b}[31mred things"),
        format!("{at}  INFO sound: plays track=music file=mus_ours area=001ebo"),
        format!("{at}  INFO sound: plays track=music file=mus_ours area=001ebo"),
        format!("{at}  INFO sound: plays track=music file=mus_theirs area=001ebo"),
    ]
    .join("\n");
    let names = ["w_lghtsbr_143", "mus_ours"].map(str::to_string);
    let (lines, music) = read_log(&log, &names);
    let found: Vec<_> = (lines.iter())
        .map(|line| (line.level, line.from.as_str(), line.times, line.names_mod))
        .collect();
    assert_eq!(
        found,
        [
            ("warning", "models", 1, true),
            ("error", "console", 1, false),
            ("error", "kjk", 1, false),
            ("warning", "scripts", 2, false),
            ("warning", "scripts", 1, false),
        ]
    );
    assert_eq!(lines[4].text, "a warning about red things");
    assert_eq!(lines[0].text, "W_Lghtsbr_143: no such texture");
    assert_eq!(music, ["mus_ours"]);
}

/// The lines of a conversation have the letters that the player sees in the
/// game, and not the numbers of the game's bytes.
#[test]
fn the_lines_of_a_conversation_have_the_letters_of_the_game() {
    let tokens = BTreeMap::from([(5, "Taris".to_string())]);
    for (code_page, bytes, wanted) in [
        (
            CodePage::Western,
            &b"To <CUSTOM5> \x97 now"[..],
            "To Taris — now",
        ),
        (CodePage::Western, b"\x93Caf\xe9\x94\x85", "“Café”…"),
        (CodePage::Cyrillic, b"\xc4\xe0 \x96 5", "Да – 5"),
    ] {
        let text = fmt_odyssey::code_page(bytes);
        let line = spoken(&text, &tokens, None, code_page);
        assert_eq!(line, wanted, "{code_page:?}");
        // Quotation marks round the line leave its letters as they are.
        assert_eq!(format!("{line:?}"), format!("\"{wanted}\""));
    }
}

/// kjk does not start the game for a mod with an error, and it says what is
/// wrong. An AI may write the pictures only where it may write files.
#[test]
fn a_mod_with_an_error_does_not_start_the_game() {
    let kjk = kjk("try-error");
    let own = kjk.paths().projects.join("ours");
    let wrong = "[[records]]\nrecord = \"tsl:override/uti/my_saber\"\n[records.fields\n";
    write_mod(&own, &mod_with(&[("records/a.rec.toml", wrong.as_bytes())]));
    let wish = |out: Option<PathBuf>| TryWish {
        dir: "ours".into(),
        out,
        ..TryWish::default()
    };
    let person = who("You", Caller::Person);
    let answer = try_mod(&kjk.service, &wish(None), &person, &mut || {}).expect("an answer");
    assert!(answer.pictures.is_empty() && answer.log_files.is_empty());
    // One mistake is one entry, with the file and the line.
    let [issue] = &answer.issues[..] else {
        panic!("{:?}", answer.issues);
    };
    assert!(issue.contains("a.rec.toml: line 3: "), "{issue}");
    // The sentence for the player names no command.
    let failure = answer.failure.as_deref().expect("a failure");
    assert!(!failure.contains("kjk mod") && !failure.contains("--"));
    assert!(answer.said().contains("did not start the game"));
    let report = serde_json::json!(answer);
    assert_eq!(report["ok"], false);
    assert_eq!(report["error_code"], "MOD_INVALID");
    assert_eq!(answer.code(), std::process::ExitCode::from(2));

    let ai = who("Claude", Caller::Ai);
    let refused = |out: &Path| {
        let tried = try_mod(&kjk.service, &wish(Some(out.into())), &ai, &mut || {});
        tried.map(|_| ()).map_err(|error| error.code)
    };
    let set = |mode| {
        access::change(kjk.paths(), Change::Mode(mode), Caller::Person).expect("changes the mode")
    };
    // Looking is always allowed, and writing needs the player's yes.
    set(Mode::Off);
    assert!(try_mod(&kjk.service, &wish(None), &ai, &mut || {}).is_ok());
    assert_eq!(refused(&own), Err(ErrorCode::AccessDisabled));
    set(Mode::Allow);
    assert_eq!(refused(&own.join("pictures")), Ok(()));
    let outside = kjk.temp.0.join("pictures");
    assert_eq!(refused(&outside), Err(ErrorCode::PathDenied));
    assert!(!outside.exists());
}

/// `kjk mod check` finds a sound that the game cannot play. It needs no
/// install of the game for that.
#[test]
fn a_sound_that_the_game_cannot_play_is_found() {
    let sound = |bytes: &[u8]| {
        let temp = Temp::new("try-sound");
        let manifest = mod_toml("ours", Game::Kotor2);
        let files = [
            ("streammusic/mus_sion.wav", bytes),
            ("mod.toml", manifest.as_bytes()),
        ];
        write_mod(&temp.0, &mod_with(&files));
        let none = Discovery {
            installs: Vec::new(),
            refusals: Vec::new(),
        };
        warnings(&temp.0, &none, None)
    };
    let mut tune = b"RIFF\x34\x00\x00\x00WAVEfmt \x10\x00\x00\x00\x01\x00\x01\x00".to_vec();
    tune.extend(22050u32.to_le_bytes());
    tune.extend(44100u32.to_le_bytes());
    tune.extend(b"\x02\x00\x10\x00data\x10\x00\x00\x00");
    tune.extend([0; 16]);
    assert_eq!(sound(&tune), (Vec::new(), true));
    let (found, strict) = sound(b"this is a text");
    let [found] = found.as_slice() else {
        panic!("{found:?}");
    };
    assert!(
        found.starts_with("ours/streammusic/mus_sion.wav: the game cannot play this file"),
        "{found}"
    );
    assert!(!strict);
}

/// The equipment screen shows the slot in which `kjk mod try` puts an item.
#[test]
fn an_item_has_a_button_in_the_equipment_screen() {
    use ui::screens::pages::slot_button;
    // The bits of `equipableslots` in the game's `baseitems.2da`.
    for (slots, button) in [
        (0x30, Some("BTN_INV_WEAP_R")),
        (0x20, Some("BTN_INV_WEAP_L")),
        (0x2, Some("BTN_INV_BODY")),
        (0x1, Some("BTN_INV_HEAD")),
        (0x400, Some("BTN_INV_BELT")),
        (0x0, None),
    ] {
        assert_eq!(slot_button(slots), button, "{slots:#x}");
    }
}

/// The mod's card in the launcher shows the close-up of an item in the hand, and
/// anything else as in the trial's first picture.
#[test]
fn the_card_shows_the_close_up_of_an_item() {
    for (names, want) in [
        (&["front", "side", "hand", "equipment"][..], Some("hand")),
        (&["front", "side"], Some("front")),
        (&["new-game-1", "new-game-2"], Some("new-game-2")),
        (&[], None),
    ] {
        let files: Vec<String> = (names.iter())
            .map(|name| format!("/pictures/{name}.png"))
            .collect();
        let want = want.map(|name| format!("/pictures/{name}.png"));
        assert_eq!(for_card(&files), want.as_ref());
    }
}
