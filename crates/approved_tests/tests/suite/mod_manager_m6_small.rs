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
    add_mod(&mut profile, "ours", dir);
    profile
}

/// Adds the mod folder `dir` to `profile` with the name `name`.
fn add_mod(profile: &mut Profile, name: &str, dir: &Path) {
    profile.layers.push(ProfileLayer {
        name: name.into(),
        kind: LayerKind::ModFolder,
        path: Some(dir.to_path_buf()),
        namespace: None,
        enabled: true,
        hidden_files: Vec::new(),
    });
}

/// The message of `kjk mod check` for `path`, which has a mistake.
fn refused(path: &Path, discovery: &Discovery) -> String {
    let (code, text) = exec_check_with_discovery(path, OutputFormat::Json, false, discovery);
    assert_eq!(code, ExitCode::from(2), "{text}");
    let report: Value = serde_json::from_str(&text).unwrap_or_else(|why| panic!("{why}: {text}"));
    report["message"].as_str().expect("a message").to_string()
}

/// `message` has one line for each of `broken`, a file and what is wrong in
/// it, and no other lines.
#[track_caller]
fn names_every(message: &str, broken: &[(&str, &str)]) {
    for (file, words) in broken {
        let lines: Vec<&str> = (message.lines())
            .filter(|line| line.contains(file))
            .collect();
        let [line] = lines.as_slice() else {
            panic!("{file}: {lines:?} in {message}");
        };
        assert!(line.contains(words), "{file}: {line}");
    }
    assert_eq!(message.lines().count(), broken.len(), "{message}");
}

/// `kjk mod check` names every file that kjk cannot read in one answer, one
/// line for each file. The check of a profile does the same for its mods, and
/// it names the mods that kjk cannot read at all.
#[test]
fn a_check_names_every_broken_file() {
    let game = Temp::new("every-broken-game");
    let discovery = small_game(&game);
    // A file, what is wrong in it, and what its line says.
    let broken: [(&str, &[u8], &str); 14] = [
        ("areas/tar_m02aa.toml", b"module = 5\n", "schema_version"),
        ("powers/one.toml", b"[power]\n", "`power` must be"),
        ("records/items.rec.toml", b"[[records]\n", "line 1"),
        ("records/more/two.rec.toml", b"\xff\xfe", "UTF-8"),
        (
            "records/talk.rec.toml",
            b"[[records]]\nrecord = \"k1:override/uti/other\"\nfields = { Cost = 5 }\n",
            "targets game k1",
        ),
        ("rules/a.toml", b"= 5\n", "line 1"),
        ("rules/b.toml", b"[no.such]\nrule = 5\n", "no.such"),
        ("rules/my rules.toml", b"", "not a safe relative path"),
        ("styles/one.toml", b"[strange]\n", "strange"),
        ("text/one.toml", b"[lines]\nName = \"x\"\n", "lower-case"),
        ("text/two.toml", b"[lines]\nname = 5\n", "must be a string"),
        ("textures/my_metal.png", b"no picture", "my_metal.png"),
        ("ui/one.toml", b"strange = 1\n", "strange"),
        ("ui/tokens.json", b"{", "line 1"),
    ];
    let sound: [(&str, &[u8]); 2] = [
        // A sound that does not play is a warning and not a broken file.
        ("override/broken.wav", b"no sound"),
        // The broken file with the tokens can define this one.
        (
            "ui/hud.toml",
            b"layout = \"hud\"\nframe = [800, 600]\n[root]\ncolor = \"color.mine\"\n",
        ),
    ];
    let temp = Temp::new("every-broken-mod");
    let mut files = whole_mod();
    let without_words = broken.map(|(file, bytes, _)| (file, bytes));
    for (file, bytes) in without_words.into_iter().chain(sound) {
        files.insert(file.into(), bytes.to_vec());
    }
    write_mod(&temp.0, &files);
    let mut wanted = broken.map(|(file, _, words)| (file, words)).to_vec();
    names_every(&refused(&temp.0, &discovery), &wanted);

    // The game stops at the first broken file of a profile.
    let more = Temp::new("every-broken-more");
    let mut profile = profile_with(&temp.0);
    type Files<'a> = &'a [(&'a str, &'a [u8])];
    let mods: [(&str, Files); 3] = [
        (
            "second",
            &[
                ("records/second.rec.toml", b"\xff\xfe"),
                ("rules/second.toml", b"= 5\n"),
            ],
        ),
        ("damaged", &[("mod.toml", b"[mod\n")]),
        ("gone", &[]),
    ];
    for (name, files) in mods {
        let dir = more.0.join(name);
        if !files.is_empty() {
            let manifest = mod_toml(name, Game::Kotor2);
            write_files(&dir, &[("mod.toml", manifest.as_bytes())]);
            write_files(&dir, files);
        }
        add_mod(&mut profile, name, &dir);
    }
    let file = more.0.join("test.toml");
    fs::write(&file, profile.to_toml()).expect("writes the profile");
    wanted.extend([
        ("second: mod file \"records/second.rec.toml\"", "UTF-8"),
        ("second/rules/second.toml", "line 1"),
        ("kjk cannot read the mod damaged", "line 1"),
        ("The files of gone are missing", ""),
    ]);
    names_every(&refused(&file, &discovery), &wanted);
}

/// kjk does not read a mod with a link to a place outside the mod's folder, and
/// it looks at the links in kjk Studio's own folder too. The check of a mod
/// names the link. The check of a profile names every such mod, and it goes on
/// with the other mods.
#[cfg(unix)]
#[test]
fn a_check_names_every_mod_with_a_link_out_of_it() {
    let game = Temp::new("links-game");
    let discovery = small_game(&game);
    let temp = Temp::new("links-mods");
    let elsewhere = temp.0.join("elsewhere.toml");
    fs::write(&elsewhere, "a secret").expect("writes a file outside the mods");
    let mut profile = Profile::stock("Test", Game::Kotor2);
    let mut wanted = Vec::new();
    for (name, link) in [
        ("first", "rules/linked.toml"),
        ("second", ".kjk-studio/project.toml"),
        ("third", ".kjk-studio/bakes"),
    ] {
        let dir = temp.0.join(name);
        write_files(
            &dir,
            &[("mod.toml", mod_toml(name, Game::Kotor2).as_bytes())],
        );
        let link = dir.join(link);
        fs::create_dir_all(link.parent().expect("a folder")).expect("makes the folder");
        std::os::unix::fs::symlink(&elsewhere, &link).expect("makes the link");
        let file = link.file_name().and_then(|name| name.to_str());
        let file = file.expect("a name").to_string();
        let message = refused(&dir, &discovery);
        assert!(message.contains(&file), "{name}: {message}");
        assert!(!message.contains("a secret"), "{name}: {message}");
        add_mod(&mut profile, name, &dir);
        wanted.push((format!("{name}: "), file));
    }
    let broken = temp.0.join("broken");
    write_files(&broken, &[("mod.toml", b"[mod\n")]);
    add_mod(&mut profile, "broken", &broken);
    wanted.push(("kjk cannot read the mod broken".into(), "line 1".into()));
    let file = temp.0.join("test.toml");
    fs::write(&file, profile.to_toml()).expect("writes the profile");
    let wanted: Vec<(&str, &str)> = (wanted.iter())
        .map(|(start, words)| (start.as_str(), words.as_str()))
        .collect();
    names_every(&refused(&file, &discovery), &wanted);
}

/// A text line with a character that the game cannot show does not stop the mod.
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
        (
            &english.1,
            "Go → on",
            b"Go ? on",
            Some("the game cannot show it"),
        ),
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
                let start = "ours/text/lines.toml: line 4: the text has the character ";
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
