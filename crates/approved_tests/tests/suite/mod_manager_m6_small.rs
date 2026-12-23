//! Tests for the four small things of milestone M6 of the mod manager: every
//! broken file in one answer, letters that the game cannot show, the pictures
//! of the menus, and what a stopped `pack` leaves behind.

use std::fs::{self, File};
use std::path::Path;
use std::process::ExitCode;
use std::time::{Duration, SystemTime};

use fmt_odyssey::{ResType, rim};
use kjk::cli_mod::{OutputFormat, exec_check_with_discovery};
use kjk::cli_mod_pkg::{PackCompression, exec_pack};
use kjk::mod_preview;
use kjk_game::installs;
use kjk_game::profile::LoadedProfile;
use serde_json::Value;
use vfs::profile::{LayerKind, Profile, ProfileLayer};
use vfs::{Discovery, Game};

use crate::mod_manager_m1::game_profiles::discovery;
use crate::mod_manager_m1::{Temp, write_files};
use crate::mod_manager_m5_content::{small_game, talk_table, warnings, whole_mod, write_mod};
use crate::mod_manager_m5_models::{mod_toml, png, tpc_of};

/// The profile of KOTOR II with the mod folder `dir` and nothing else.
fn profile_with(dir: &Path) -> Profile {
    let mut profile = Profile::stock("Test", Game::Kotor2);
    profile.layers.push(ProfileLayer {
        name: "ours".into(),
        kind: LayerKind::ModFolder,
        path: Some(dir.to_path_buf()),
        namespace: None,
        enabled: true,
        hidden_files: Vec::new(),
    });
    profile
}

/// `kjk mod check` names every file that kjk cannot read in one answer, one
/// line for each file. The check of a profile does the same for its mods.
#[test]
fn a_check_names_every_broken_file() {
    let game = Temp::new("every-broken-game");
    let discovery = small_game(&game);
    // A file, what is wrong in it, and what its line says.
    let broken: [(&str, &[u8], &str); 11] = [
        ("areas/tar_m02aa.toml", b"module = 5\n", "schema_version"),
        ("override/broken.wav", b"no sound", ""),
        ("powers/one.toml", b"[power]\n", "`power` must be"),
        ("records/items.rec.toml", b"[[records]\n", "line 1"),
        ("records/more/two.rec.toml", b"\xff\xfe", "UTF-8"),
        (
            "records/talk.rec.toml",
            b"[[records]]\nrecord = \"k1:override/uti/other\"\nfields = { Cost = 5 }\n",
            "targets game k1",
        ),
        ("styles/one.toml", b"[strange]\n", "strange"),
        ("text/one.toml", b"[lines]\nName = \"x\"\n", "lower-case"),
        ("text/two.toml", b"[lines]\nname = 5\n", "must be a string"),
        ("textures/my_metal.png", b"no picture", "my_metal.png"),
        ("ui/one.toml", b"strange = 1\n", "strange"),
    ];
    let temp = Temp::new("every-broken-mod");
    let mut files = whole_mod();
    for (file, bytes, _) in broken {
        files.insert(file.into(), bytes.to_vec());
    }
    write_mod(&temp.0, &files);
    let profile = temp.0.join("test.toml");
    fs::write(&profile, profile_with(&temp.0).to_toml()).expect("writes the profile");

    let read = |path: &Path| -> Value {
        let (code, text) = exec_check_with_discovery(path, OutputFormat::Json, false, &discovery);
        assert_eq!(code, ExitCode::from(2), "{text}");
        serde_json::from_str(&text).unwrap_or_else(|why| panic!("{why}: {text}"))
    };
    let report = read(&temp.0);
    let message = report["message"].as_str().expect("a message");
    let mut named = 0;
    for (file, _, words) in broken {
        let lines: Vec<&str> = (message.lines())
            .filter(|line| line.contains(file))
            .collect();
        // A sound that does not play is a warning and not a broken file.
        if words.is_empty() {
            assert!(lines.is_empty(), "{file}: {lines:?}");
            continue;
        }
        let [line] = lines.as_slice() else {
            panic!("{file}: {lines:?} in {message}");
        };
        assert!(line.contains(words), "{file}: {line}");
        named += 1;
    }
    assert_eq!(message.lines().count(), named, "{message}");

    // The profile does not load with the broken files, and its check says so.
    let report = read(&profile);
    let message = report["message"].as_str().expect("a message");
    assert!(!message.is_empty(), "{report}");
}

/// A text line with a letter that the game cannot show does not stop the mod.
/// The game shows a question mark in its place, and `kjk mod check` names the
/// file and the line.
#[test]
fn a_strange_letter_becomes_a_question_mark() {
    let game = |name: &str, line: &[u8]| {
        let temp = Temp::new(name);
        let discovery = small_game(&temp);
        write_files(&temp.0.join("tsl"), &[("dialog.tlk", &talk_table(&[line]))]);
        (temp, discovery)
    };
    let english = game("mark-english", b"Yes");
    let russian = game("mark-russian", b"\xc4\xe0");
    let cases: [(&Discovery, &str, &[u8], Option<&str>); 5] = [
        (&english.1, "Café", b"Caf\xe9", None),
        (&english.1, "Он там", b"?? ???", Some("another language")),
        (&english.1, "Go → on", b"Go ? on", Some("no picture of it")),
        (&russian.1, "Он", b"\xce\xed", None),
        (&russian.1, "Où", b"O?", Some("another language")),
    ];
    for (discovery, text, want, warned) in cases {
        let temp = Temp::new("mark-mod");
        let mut files = whole_mod();
        let lines = format!("# A comment: →\n[lines]\nother = \"Yes\"\nname = \"{text}\"\n");
        files.insert("text/lines.toml".into(), lines.into_bytes());
        write_mod(&temp.0, &files);

        let (found, _) = warnings(&temp.0, discovery, None);
        match (warned, found.as_slice()) {
            (None, []) => {}
            (Some(words), [found]) => {
                let start = "ours/text/lines.toml: line 4: the text has the letter ";
                assert!(found.starts_with(start), "{text}: {found}");
                assert!(found.contains(words), "{text}: {found}");
                assert!(found.contains("question mark"), "{text}: {found}");
            }
            (warned, found) => panic!("{text}: {found:?}, not {warned:?}"),
        }

        let loaded = LoadedProfile::from_profile(profile_with(&temp.0), None).expect(text);
        let install = installs::open_with_profile(discovery, Game::Kotor2, &loaded, None);
        let install = install.unwrap_or_else(|why| panic!("{text}: {why}"));
        let talk = install.base().expect(text).talk.get().expect("the lines");
        let shown = |wanted: &[u8]| talk.entries.iter().any(|entry| entry.text == wanted);
        assert!(shown(want), "{text}");
        assert!(shown(b"Yes"), "{text}");
    }
}

/// `kjk mod preview --stock` finds the pictures of the menus for a mod of
/// KOTOR, whose menus show the pictures of KOTOR II. Without KOTOR II it says
/// why it cannot find them.
#[test]
fn a_mod_of_kotor_gets_the_pictures_of_the_menus() {
    let temp = Temp::new("menu-pictures");
    let picture = |name: &str, alpha| tpc_of(name, &png(8, 8, alpha), None).expect("a texture");
    let own = picture("own", 255);
    let (both, menus) = (picture("both", 200), picture("both", 100));
    let whole = discovery(&temp);
    for (game, first, second) in [
        ("k1", ("own", &own), ("both", &both)),
        ("tsl", ("menu", &own), ("both", &menus)),
    ] {
        let textures = [first, second].map(|(name, bytes)| {
            let name: String = name.into();
            (name, ResType::TPC, bytes.clone())
        });
        let archive = rim::write(&textures).expect("an archive");
        write_files(&temp.0.join(game), &[("rims/global.rim", &archive)]);
    }
    let alone = Discovery {
        installs: (whole.installs.iter())
            .filter(|install| install.game == Game::Kotor1)
            .cloned()
            .collect(),
        refusals: Vec::new(),
    };
    let (k1, tsl) = (Game::Kotor1, Game::Kotor2);
    let (games, of_menus) = ("the game's own picture", "the picture of KOTOR II");
    let missing = "KOTOR II is not installed";
    // The installs, the mod's game, the texture, and what the answer says.
    let cases: [(&Discovery, Game, &str, Result<&str, bool>); 8] = [
        (&whole, k1, "own", Ok(games)),
        (&whole, k1, "MENU", Ok(of_menus)),
        (&whole, k1, "both", Ok(games)),
        (&whole, k1, "nowhere", Err(false)),
        (&whole, tsl, "menu", Ok(games)),
        (&whole, tsl, "own", Err(false)),
        (&alone, k1, "own", Ok(games)),
        (&alone, k1, "menu", Err(true)),
    ];
    for (n, (discovery, game, name, want)) in cases.into_iter().enumerate() {
        let out = temp.0.join(format!("out-{n}"));
        fs::create_dir_all(&out).expect("makes the folder");
        let answer = mod_preview::stock(discovery, "ours", game, name, &out);
        match (answer, want) {
            (Ok(answer), Ok(want)) => {
                assert!(!answer.pictures.is_empty(), "{game:?} {name}");
                for picture in &answer.pictures {
                    assert!(Path::new(picture).is_file(), "{game:?} {name}: {picture}");
                }
                let shows = &answer.shown[0].pictures[0].shows;
                assert!(shows.starts_with(want), "{game:?} {name}: {shows}");
            }
            (Err(error), Err(not_there)) => {
                let said = error.full();
                assert!(said.contains(name), "{game:?} {name}: {said}");
                assert_eq!(said.contains(missing), not_there, "{game:?} {name}: {said}");
            }
            (got, want) => panic!("{game:?} {name}: {got:?}, not {want:?}"),
        }
    }
}

/// `kjk mod pack` removes a temporary file that a stopped `pack` left beside
/// the package. A temporary file that is still written, the temporary file of
/// another package and every other file stay.
#[test]
fn a_package_removes_what_a_stopped_one_left() {
    let temp = Temp::new("left-by-pack");
    let manifest = mod_toml("ours", Game::Kotor2);
    write_files(&temp.0, &[("ours/mod.toml", manifest.as_bytes())]);
    let out = temp.0.join("out");
    let hour = Duration::from_secs(60 * 60);
    // A file, its age, and whether it stays.
    let files = [
        (".ours.kjkmod.77-0-123.tmp", hour, false),
        (".ours.kjkmod.78-0-124.tmp", Duration::ZERO, true),
        (".other.kjkmod.77-0-123.tmp", hour, true),
        (".ours.kjkmod.notes.tmp", hour, true),
        ("ours.kjkmod.tmp", hour, true),
    ];
    for (name, age, _) in files {
        write_files(&out, &[(name, b"half")]);
        let file = File::options().write(true).open(out.join(name));
        let file = file.expect("opens the file");
        file.set_modified(SystemTime::now() - age).expect("an age");
    }
    let (code, text) = exec_pack(
        &temp.0.join("ours"),
        Some(&out.join("ours.kjkmod")),
        PackCompression::Store,
        None,
        OutputFormat::Json,
    );
    assert_eq!(code, ExitCode::SUCCESS, "{text}");
    assert!(out.join("ours.kjkmod").is_file());
    for (name, _, stays) in files {
        assert_eq!(out.join(name).exists(), stays, "{name}");
    }
}
