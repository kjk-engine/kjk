//! The save editor's window for importing saves of the original games
//! (`save_editor::model::vanilla` and `save_editor::model::importer`),
//! proposed 2026-12-13 for the vanilla save import's fifth phase
//! (`docs/vanilla-save-import-plan.md`), awaiting approval.
//!
//! The discovery is tested with fake folder trees of Windows, macOS and
//! Linux (the Steam Deck's) in a scratch folder, filled with synthetic
//! saves. No real save folder is read. The window's model is tested with
//! steps of the test's own, and with the editor's own steps on a fake tree
//! with no install of the games. No window opens.

use crate::vanilla_gff;

use std::collections::BTreeMap;
use std::io::{Cursor, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use fmt_odyssey::erf::{self, ErfKind};
use fmt_odyssey::gff::{Gff, GffField, GffValue};
use save_editor::model::importer::{
    self, Check, Finding, Importer, Real, Stage, Steps, Stop, Written,
};
use save_editor::model::vanilla::{self, Found, Platform, Summary, Surroundings};
use save_import::{Refusal, Report};
use vanilla_gff::*;
use vfs::Game;

/// A scratch folder of the test's own, emptied first and removed after.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Scratch {
        let root =
            std::env::temp_dir().join(format!("kjk-vanilla-window-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).expect("the scratch folder is made");
        Scratch(root)
    }

    fn at(&self, relative: &str) -> PathBuf {
        self.0.join(relative)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The module a fake save of `game` was made in.
fn module(game: Game) -> &'static str {
    match game {
        Game::Kotor1 => "end_m01aa",
        _ => "101per",
    }
}

/// The files of a synthetic save of `game` named `name`, made `played`
/// seconds into the game. An autosave has no screenshot and names a
/// loading screen.
fn save_files(game: Game, name: &str, played: u32, autosave: bool) -> Vec<(&'static str, Vec<u8>)> {
    let mut info: Fields = vec![
        ("SAVEGAMENAME", text(name)),
        ("AREANAME", text("Test area")),
        ("LASTMODULE", resref(module(game))),
        ("TIMEPLAYED", GffValue::Dword(played)),
    ];
    let mut party: Fields = Vec::new();
    match game {
        Game::Kotor1 => info.push(("STORYHINT", GffValue::Byte(1))),
        _ => {
            info.push(("PCNAME", text("Tester")));
            party.push(("PT_ITEM_CHEMICAL", GffValue::Int(3)));
        }
    }
    if autosave {
        info.extend([
            ("PCAUTOSAVE", GffValue::Byte(1)),
            ("SCREENSHOT", resref("load_test")),
        ]);
    }
    let mut files = vec![
        ("savenfo.res", gff(b"NFO ", info)),
        ("PARTYTABLE.res", gff(b"PT  ", party)),
        ("GLOBALVARS.res", gff(b"GVT ", Vec::new())),
        (
            "SAVEGAME.sav",
            erf::write(ErfKind::Mod, &[]).expect("SAVEGAME.sav writes"),
        ),
    ];
    if !autosave {
        files.push(("Screen.tga", tga(4, 4)));
    }
    files
}

/// `files` written into `folder`, each dated `age` seconds ago.
fn write_files(folder: &Path, files: &[(&str, Vec<u8>)], age: u64) {
    std::fs::create_dir_all(folder).expect("the save folder is made");
    let when = SystemTime::now() - Duration::from_secs(age);
    for (name, bytes) in files {
        let path = folder.join(name);
        std::fs::write(&path, bytes).expect("a save file writes");
        std::fs::File::options()
            .write(true)
            .open(&path)
            .and_then(|file| file.set_modified(when))
            .expect("a save file is dated");
    }
}

/// A synthetic save of `game` written as `folder`, dated `age` seconds ago.
/// Its name is the part of the folder's name after " - ".
fn write_save(folder: &Path, game: Game, age: u64) {
    let name = saved_name(folder);
    let autosave = name.contains("AUTOSAVE");
    write_files(folder, &save_files(game, &name, 3725, autosave), age);
}

fn saved_name(folder: &Path) -> String {
    let folder = folder.file_name().expect("a save folder has a name");
    let folder = folder.to_string_lossy();
    folder
        .split_once(" - ")
        .map_or(folder.to_string(), |(_, name)| name.to_string())
}

/// A platform's fake tree: the variables, home folder, kjk installs and
/// Steam libraries (each below the scratch folder), the saves each place
/// must find, and saves in places of other platforms, which must not be
/// found.
struct Tree {
    platform: Platform,
    vars: &'static [(&'static str, &'static str)],
    home: Option<&'static str>,
    installs: &'static [(Game, &'static str)],
    libraries: &'static [&'static str],
    saves: &'static [(Game, &'static str)],
    elsewhere: &'static [(Game, &'static str)],
}

const LOCAL_WIN: &str = "C/Users/someone/AppData/Local";

const WINDOWS: Tree = Tree {
    platform: Platform::Windows,
    vars: &[
        ("SystemDrive", "C"),
        ("ProgramFiles", "C/Program Files"),
        ("ProgramFiles(x86)", "C/Program Files (x86)"),
        ("APPDATA", "C/Users/someone/AppData/Roaming"),
        ("LOCALAPPDATA", LOCAL_WIN),
    ],
    home: Some("C/Users/someone"),
    installs: &[(Game::Kotor1, "D/Games/kotor for kjk")],
    libraries: &["C/Program Files (x86)/Steam"],
    saves: &[
        (
            Game::Kotor1,
            "C/Program Files (x86)/Steam/steamapps/common/swkotor/saves/000001 - Steam",
        ),
        (
            Game::Kotor2,
            "C/Program Files (x86)/Steam/steamapps/common/Knights of the Old Republic II/Saves/000002 - SteamLocal",
        ),
        (
            Game::Kotor2,
            "C/Program Files (x86)/Steam/steamapps/common/Knights of the Old Republic II/cloudsaves/12345678/000003 - Cloud",
        ),
        (
            Game::Kotor2,
            "C/Program Files (x86)/Steam/steamapps/common/Knights of the Old Republic II/cloudsaves/12345678/000003 - Cloud/000007 - Copy",
        ),
        (
            Game::Kotor1,
            "C/GOG Games/Star Wars - KotOR/saves/000004 - Gog",
        ),
        (
            Game::Kotor2,
            "C/Program Files (x86)/GOG Galaxy/Games/Star Wars - KotOR2/saves/000005 - Galaxy",
        ),
        (
            Game::Kotor2,
            "C/Program Files/LucasArts/SWKotOR2/saves/000006 - Disc",
        ),
        (
            Game::Kotor1,
            "C/Users/someone/AppData/Local/VirtualStore/Program Files (x86)/LucasArts/SWKotOR/saves/000008 - VirtualStore",
        ),
        (
            Game::Kotor2,
            "C/Users/someone/AppData/Roaming/LucasArts/kotor2/saves/000009 - Roaming",
        ),
        (Game::Kotor1, "D/Games/kotor for kjk/saves/000010 - Kjk"),
    ],
    elsewhere: &[
        (
            Game::Kotor1,
            "C/Users/someone/Library/Application Support/Knights of the Old Republic/saves/000011 - Mac",
        ),
        (
            Game::Kotor2,
            "C/Users/someone/.local/share/aspyr-media/kotor2/saves/000012 - Linux",
        ),
    ],
};

const MACOS: Tree = Tree {
    platform: Platform::MacOs,
    vars: &[("APPDATA", "home/AppData/Roaming")],
    home: Some("home"),
    installs: &[],
    libraries: &["home/Library/Application Support/Steam"],
    saves: &[
        (
            Game::Kotor1,
            "home/Library/Application Support/Knights of the Old Republic/saves/000002 - Game1",
        ),
        (
            Game::Kotor2,
            "home/Library/Application Support/Steam/steamapps/common/Knights of the Old Republic II/cloudsaves/12345678/000001 - AUTOSAVE",
        ),
        (
            Game::Kotor2,
            "home/Library/Application Support/Star Wars Knights of the Old Republic II/saves/000003 - Standalone",
        ),
        (
            Game::Kotor2,
            "home/Library/Containers/com.aspyr.kotor2.appstore/Data/Library/Application Support/Star Wars Knights of the Old Republic II/saves/000004 - AppStore",
        ),
    ],
    elsewhere: &[(
        Game::Kotor1,
        "home/AppData/Roaming/LucasArts/kotor/saves/000005 - Windows",
    )],
};

const LINUX: Tree = Tree {
    platform: Platform::Linux,
    vars: &[("XDG_DATA_HOME", "home/data")],
    home: Some("home"),
    installs: &[],
    libraries: &["home/.local/share/Steam", "sd/SteamLibrary"],
    saves: &[
        (
            Game::Kotor2,
            "home/data/aspyr-media/kotor2/saves/000001 - Native",
        ),
        (
            Game::Kotor1,
            "home/.local/share/Steam/steamapps/common/swkotor/saves/000002 - Proton",
        ),
        (
            Game::Kotor1,
            "home/.local/share/Steam/steamapps/compatdata/32370/pfx/drive_c/users/steamuser/AppData/Roaming/LucasArts/kotor/saves/000003 - Prefix",
        ),
        (
            Game::Kotor2,
            "sd/SteamLibrary/steamapps/common/Knights of the Old Republic II/cloudsaves/555/000004 - Card",
        ),
        (
            Game::Kotor2,
            "sd/SteamLibrary/steamapps/compatdata/208580/pfx/drive_c/users/steamuser/AppData/Local/VirtualStore/Program Files (x86)/LucasArts/SWKotOR2/saves/000005 - CardPrefix",
        ),
    ],
    elsewhere: &[(
        Game::Kotor2,
        "home/Library/Application Support/Star Wars Knights of the Old Republic II/saves/000006 - Mac",
    )],
};

impl Tree {
    fn surroundings(&self, scratch: &Scratch) -> Surroundings {
        Surroundings {
            platform: self.platform,
            home: self.home.map(|home| scratch.at(home)),
            vars: self
                .vars
                .iter()
                .map(|(name, value)| (name.to_string(), scratch.at(value).display().to_string()))
                .collect(),
            installs: self
                .installs
                .iter()
                .map(|(game, root)| (*game, scratch.at(root)))
                .collect(),
            steam_libraries: self
                .libraries
                .iter()
                .map(|library| scratch.at(library))
                .collect(),
        }
    }
}

/// Each found save's path below `scratch` and its game.
fn found_paths(scratch: &Scratch, found: &[Found]) -> Vec<(String, Option<Game>)> {
    found
        .iter()
        .map(|found| {
            let relative = found.path.strip_prefix(&scratch.0).unwrap_or(&found.path);
            (
                relative.display().to_string().replace('\\', "/"),
                found.game,
            )
        })
        .collect()
}

/// Each platform's places are where the saves are found: Steam installs
/// and Steam Cloud's account folders (with `Saves` in either case), GOG,
/// the CD's installs and the copy Windows keeps of them, the user's
/// folders, the Mac versions' folders, the Linux version's folder, and the
/// Windows folders inside Proton, on a second Steam library too. A save
/// copied into another save is found as well. The saves are listed newest
/// first, each with the game, name, area, module, time played, character
/// and screenshot read from its files. Saves in other platforms' places are
/// not found.
#[test]
fn discovery_finds_saves_on_each_platform() {
    approved_tests::init_stage_plugins();
    for (label, tree) in [("windows", WINDOWS), ("macos", MACOS), ("linux", LINUX)] {
        let scratch = Scratch::new(label);
        // Each save is a minute older than the one before it.
        for (age, (game, folder)) in tree.saves.iter().chain(tree.elsewhere).enumerate() {
            write_save(&scratch.at(folder), *game, 60 * age as u64 + 60);
        }
        let places = vanilla::places(&tree.surroundings(&scratch));
        let found = vanilla::find(&places);
        let wanted: Vec<(String, Option<Game>)> = tree
            .saves
            .iter()
            .map(|(game, folder)| (folder.to_string(), Some(*game)))
            .collect();
        assert_eq!(
            found_paths(&scratch, &found),
            wanted,
            "{label}: the saves found, newest first"
        );
        for found in &found {
            let summary = found
                .summary
                .as_ref()
                .unwrap_or_else(|why| panic!("{label}: {why}"));
            let game = summary.game;
            assert_eq!(summary.name, saved_name(&found.path), "{label}");
            assert_eq!(
                (
                    summary.area.as_str(),
                    summary.module.as_str(),
                    summary.played
                ),
                ("Test area", module(game), 3725),
                "{label}: {}",
                found.folder
            );
            let character = (game == Game::Kotor2).then(|| "Tester".to_string());
            assert_eq!(summary.character, character, "{label}: {}", found.folder);
            assert_eq!(
                summary.screen.is_none(),
                summary.autosave,
                "{label}: an autosave has no screenshot"
            );
            if summary.autosave {
                assert_eq!(summary.loading_screen.as_deref(), Some("load_test"));
            }
        }
        assert!(
            places
                .iter()
                .all(|place| place.folder.starts_with(&scratch.0)),
            "{label}: every place is below the fake tree"
        );
    }
}

/// A folder that is not a whole save is listed with the reason it cannot be
/// imported, by its folder's name: a save without its main file (as the
/// damaged K1 quicksave on the owner's machine), one without its
/// information file, an empty folder named like a save, one whose files
/// disagree on their game, and one that cannot be opened. A save whose
/// information file does not read can still be imported: it is listed by
/// its folder's name with a note. A folder with only a picture is not a
/// save.
#[test]
fn discovery_lists_damaged_saves_with_the_reason() {
    approved_tests::init_stage_plugins();
    let scratch = Scratch::new("damaged");
    let saves = scratch.at("saves");
    let all = save_files(Game::Kotor1, "Whole", 60, false);
    let without = |left_out: &[&str]| -> Vec<(&str, Vec<u8>)> {
        all.iter()
            .filter(|(name, _)| !left_out.contains(name))
            .cloned()
            .collect()
    };
    write_files(
        &saves.join("000000 - QUICKSAVE"),
        &without(&["savenfo.res", "SAVEGAME.sav", "Screen.tga"]),
        60,
    );
    write_files(
        &saves.join("000001 - NoInfo"),
        &without(&["savenfo.res"]),
        120,
    );
    std::fs::create_dir_all(saves.join("000002 - Empty")).expect("an empty folder is made");
    let mut cut_info = all.clone();
    cut(&mut cut_info[0].1);
    write_files(&saves.join("000003 - CutInfo"), &cut_info, 180);
    let mut mixed = all.clone();
    mixed[1] = save_files(Game::Kotor2, "Mixed", 60, false)[1].clone();
    write_files(&saves.join("000004 - Mixed"), &mixed, 240);
    write_files(&saves.join("Pictures"), &[("Screen.tga", tga(2, 2))], 300);
    let missing_main = "This save is missing its main file (SAVEGAME.sav), so it is damaged and cannot be imported.";
    let missing_info = "This save is missing its information file (savenfo.res), so it is damaged and cannot be imported.";
    #[cfg_attr(not(unix), allow(unused_mut))]
    let mut wanted: Vec<(&str, Result<Option<&str>, String>)> = vec![
        ("000000 - QUICKSAVE", Err(missing_main.into())),
        ("000001 - NoInfo", Err(missing_info.into())),
        ("000002 - Empty", Err(missing_main.into())),
        (
            "000003 - CutInfo",
            Ok(Some(
                "The save's information file does not read, so its name and area are not shown. The import can still bring the save over.",
            )),
        ),
        ("000004 - Mixed", Err(Refusal::GameUnclear.to_string())),
    ];
    #[cfg(unix)]
    let locked = {
        use std::os::unix::fs::PermissionsExt;
        let locked = saves.join("000005 - Locked");
        write_files(&locked, &all, 360);
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000))
            .expect("the folder is locked");
        // A user who may open every folder, such as root on a build
        // machine, still opens it, and then it is an ordinary save.
        let summary = if std::fs::read_dir(&locked).is_err() {
            Err("This folder could not be opened".into())
        } else {
            Ok(None)
        };
        wanted.push(("000005 - Locked", summary));
        locked
    };
    let found = vanilla::find(&[vanilla::Place {
        game: Game::Kotor1,
        folder: saves.clone(),
        exists: true,
    }]);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o755));
    }
    // Folders with no files are dated by the folder, so the order is not
    // compared here.
    let mut got: Vec<(&str, Result<Option<&str>, String>)> = found
        .iter()
        .map(|found| {
            let summary = match &found.summary {
                Ok(summary) => Ok(summary.note.as_deref()),
                // A folder that cannot be opened is told with the system's
                // own words after the sentence's start.
                Err(why) if why.starts_with("This folder could not be opened") => {
                    Err("This folder could not be opened".into())
                }
                Err(why) => Err(why.clone()),
            };
            (found.folder.as_str(), summary)
        })
        .collect();
    got.sort_by_key(|(folder, _)| *folder);
    assert_eq!(got, wanted);
    let cut_save = found
        .iter()
        .find(|found| found.folder == "000003 - CutInfo")
        .and_then(|found| found.summary.as_ref().ok())
        .expect("the save with a cut information file lists");
    assert_eq!(cut_save.name, "000003 - CutInfo", "named by its folder");
    assert!(found.iter().all(|found| found.game == Some(Game::Kotor1)));
}

/// A zip holding `files` in the folder `folder`.
fn zip_of(folder: &str, files: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, bytes) in files {
        writer
            .start_file(
                format!("{folder}/{name}"),
                zip::write::SimpleFileOptions::default(),
            )
            .expect("a zip entry starts");
        writer.write_all(bytes).expect("a zip entry writes");
    }
    writer.finish().expect("the zip finishes").into_inner()
}

/// What the player chooses by hand is read: a save's folder is that save, a
/// folder of saves is every save in it, newest first, and a `.zip` is the
/// save it holds. A folder with no save, a `.zip` with none and a file of
/// another kind are each one entry that says why.
#[test]
fn discovery_reads_what_the_player_chooses() {
    approved_tests::init_stage_plugins();
    let scratch = Scratch::new("chosen");
    let saves = scratch.at("copied saves");
    write_save(&saves.join("000001 - Older"), Game::Kotor1, 600);
    write_save(&saves.join("000002 - Newer"), Game::Kotor2, 60);
    std::fs::create_dir_all(scratch.at("nothing")).expect("an empty folder is made");
    std::fs::write(
        scratch.at("save.zip"),
        zip_of(
            "000003 - Zipped",
            &save_files(Game::Kotor2, "Zipped", 60, false),
        ),
    )
    .expect("the zip writes");
    std::fs::write(
        scratch.at("empty.zip"),
        zip_of("x", &[("readme.txt", b"hi".to_vec())]),
    )
    .expect("the zip writes");
    std::fs::write(scratch.at("notes.txt"), b"hello").expect("the file writes");
    let listed = |path: &str| -> Vec<(String, Result<String, String>)> {
        vanilla::chosen(&scratch.at(path))
            .into_iter()
            .map(|found| (found.folder, found.summary.map(|summary| summary.name)))
            .collect()
    };
    let ok = |folder: &str, name: &str| (folder.to_string(), Ok(name.to_string()));
    assert_eq!(
        listed("copied saves/000001 - Older"),
        [ok("000001 - Older", "Older")]
    );
    assert_eq!(
        listed("copied saves"),
        [ok("000002 - Newer", "Newer"), ok("000001 - Older", "Older")]
    );
    assert_eq!(listed("save.zip"), [ok("save.zip", "Zipped")]);
    let refused = |path: &str| {
        let found = listed(path);
        assert_eq!(found.len(), 1, "{path}: {found:?}");
        found[0].1.clone().expect_err(path)
    };
    assert!(refused("nothing").starts_with("No save of KOTOR or KOTOR 2 is in this folder."));
    assert!(
        refused("empty.zip").starts_with("The .zip file does not contain a save that can be read.")
    );
    assert_eq!(
        refused("notes.txt"),
        "This is not a save's folder or a .zip file."
    );
}

/// `files` of a synthetic save, with `TIMESTAMP` set to `filetime` in the
/// information file.
fn stamped(mut files: Vec<(&'static str, Vec<u8>)>, filetime: u64) -> Vec<(&'static str, Vec<u8>)> {
    let mut info = Gff::parse(&files[0].1).expect("the information file reads");
    info.root.fields.push(GffField {
        label: b"TIMESTAMP".to_vec(),
        value: GffValue::Dword64(filetime),
    });
    files[0].1 = info.write();
    files
}

/// A save is dated by the time it records, which only KOTOR 2's saves have.
/// A save copied today therefore still shows the day it was made, in the
/// list, in its details and in a `.zip`. A save that records no time, as
/// every K1 save, or that records 0, is dated by its files, and its details
/// say so. The list is sorted newest first by these dates.
#[test]
fn saves_are_dated_by_the_time_they_record() {
    approved_tests::init_stage_plugins();
    // 15 June 2010 at 12:30 UTC, as a Windows FILETIME.
    const MADE: u64 = 129_210_786_000_000_000;
    const MADE_SHOWN: &str = "2010-06-15 12:30 (UTC)";
    let scratch = Scratch::new("dated");
    let saves = scratch.at("saves");
    let recorded = stamped(save_files(Game::Kotor2, "Recorded", 60, false), MADE);
    write_files(&saves.join("000001 - Recorded"), &recorded, 60);
    write_save(&saves.join("000002 - Files"), Game::Kotor1, 600);
    let zero = stamped(save_files(Game::Kotor2, "Zero", 60, false), 0);
    write_files(&saves.join("000003 - Zero"), &zero, 1200);
    std::fs::write(scratch.at("save.zip"), zip_of("000004 - Zipped", &recorded))
        .expect("the zip writes");

    let found = vanilla::chosen(&saves);
    let listed: Vec<&str> = found.iter().map(|found| found.folder.as_str()).collect();
    assert_eq!(
        listed,
        ["000002 - Files", "000003 - Zero", "000001 - Recorded"],
        "newest first, the recorded save by its own date"
    );
    let no_record = "This save does not record when it was made, so this is the date its files were last changed.";
    for found in &found {
        let line = vanilla::saved_line(found);
        if found.folder == "000001 - Recorded" {
            assert!(found.recorded().is_some(), "{}", found.folder);
            assert_eq!(line, MADE_SHOWN);
            assert!(found.modified > found.saved(), "the files are newer");
        } else {
            assert_eq!(found.recorded(), None, "{}", found.folder);
            assert_eq!(found.saved(), found.modified, "{}", found.folder);
            assert!(line.ends_with(no_record), "{}: {line}", found.folder);
        }
    }
    let zipped = vanilla::chosen(&scratch.at("save.zip"));
    assert_eq!(vanilla::saved_line(&zipped[0]), MADE_SHOWN);
}

/// The time played in words.
#[test]
fn time_played_in_words() {
    approved_tests::init_stage_plugins();
    let cases = [
        (0, "less than a minute"),
        (59, "less than a minute"),
        (60, "1 minute"),
        (2700, "45 minutes"),
        (3600, "1 hour"),
        (3725, "1 hour 2 minutes"),
        (43_500, "12 hours 5 minutes"),
    ];
    for (seconds, words) in cases {
        assert_eq!(vanilla::played(seconds), words, "{seconds} seconds");
    }
}

// --- The window's model ---------------------------------------------------

/// A save found by the test's own steps: its folder's name says what the
/// steps do with it, and a name starting with `damaged` does not read.
fn listed_save(name: &str, modified: u64) -> Found {
    let summary = if name.starts_with("damaged") {
        Err("This save is missing its main file (SAVEGAME.sav), so it is damaged and cannot be imported.".into())
    } else {
        Ok(Summary {
            game: Game::Kotor1,
            name: name.to_string(),
            area: "Test area".into(),
            module: "end_m01aa".into(),
            character: None,
            played: 60,
            saved_at: None,
            autosave: false,
            screen: None,
            loading_screen: None,
            note: None,
        })
    };
    Found {
        path: PathBuf::from("saves").join(name),
        folder: name.to_string(),
        game: Some(Game::Kotor1),
        modified,
        summary,
    }
}

/// Steps that answer by the save's name: `stopped` stops the check,
/// `refused` is refused, `panics` panics, `unwritable` is checked but
/// cannot be written, and any other save is checked and written. A folder
/// chosen by hand named `nothing` holds no save.
struct Scripted;

fn stop(why: &str) -> Stop {
    Stop {
        why: why.into(),
        advice: "Try another save.".into(),
    }
}

impl Steps for Scripted {
    type Ticket = String;

    fn find(&self) -> Finding {
        Finding {
            places: Vec::new(),
            saves: [
                "ready",
                "damaged",
                "stopped",
                "refused",
                "unwritable",
                "panics",
            ]
            .iter()
            .enumerate()
            .map(|(age, name)| listed_save(name, 1000 - age as u64))
            .collect(),
        }
    }

    fn chosen(&self, path: &Path) -> Vec<Found> {
        match path.to_str() {
            Some("nothing") => Vec::new(),
            Some(name) => vec![listed_save(name, 0), listed_save("ready", 0)],
            None => Vec::new(),
        }
    }

    fn check(&self, path: &Path) -> Check<String> {
        let name = path
            .file_name()
            .map_or(String::new(), |name| name.to_string_lossy().into_owned());
        match name.as_str() {
            "stopped" => Check::Stopped(stop("The save could not be read.")),
            "panics" => panic!("a fault in the check"),
            "refused" => Check::Reported {
                report: Report {
                    save: name,
                    refusal: Some(Refusal::NoPlayer),
                    ..Report::default()
                },
                name: None,
                ticket: None,
            },
            _ => Check::Reported {
                report: Report {
                    save: name.clone(),
                    ..Report::default()
                },
                name: Some(format!("{name} (from KOTOR)")),
                ticket: Some(name),
            },
        }
    }

    fn import(&self, ticket: &String, report: &str, root: &Path) -> Result<Written, Stop> {
        assert!(
            report.contains(ticket.as_str()),
            "the report's text is kept with the save"
        );
        match ticket.as_str() {
            "unwritable" => Err(stop("The save could not be written.")),
            _ => Ok(Written {
                id: "0007".into(),
                name: format!("{ticket} (from KOTOR)"),
                root: root.to_path_buf(),
                notes: Vec::new(),
            }),
        }
    }
}

/// The window as it opens, with the discovery done.
fn opened() -> Importer<Scripted> {
    let mut window = Importer::new(Scripted);
    window.wait();
    window
}

/// The place of save `name` in the window's list.
fn index_of(window: &Importer<Scripted>, name: &str) -> usize {
    window
        .saves
        .iter()
        .position(|found| found.folder == name)
        .unwrap_or_else(|| panic!("the list has {name}"))
}

/// Save `name` picked and checked, with the check done.
fn checked(window: &mut Importer<Scripted>, name: &str) {
    window.pick(index_of(window, name));
    window.check();
    assert_eq!(window.stage, Stage::Checking);
    assert!(window.busy().is_some() && !window.can_pick() && !window.can_check());
    window.wait();
}

/// The window opens with the saves found and none picked. A save that does
/// not read can be picked but not checked. A check shows the report, and
/// the import is allowed only after a check that is not refused. A check
/// that stops says why, a refused check shows the refusal and what to do,
/// and a check whose thread panics fails with the editor's fault. While a
/// step runs, no other save can be picked.
#[test]
fn import_window_checks_the_picked_save() {
    approved_tests::init_stage_plugins();
    let mut window = opened();
    assert!(!window.looking());
    assert_eq!(window.stage, Stage::Choosing);
    assert_eq!(window.saves.len(), 6);
    assert!(!window.can_check() && !window.can_import());
    window.pick(index_of(&window, "damaged"));
    assert_eq!(window.stage, Stage::Picked);
    assert!(!window.can_check(), "a damaged save cannot be checked");
    window.check();
    assert_eq!(window.stage, Stage::Picked, "check does nothing for it");

    let cases: [(&str, Stage, bool); 4] = [
        (
            "stopped",
            Stage::Stopped(stop("The save could not be read.")),
            false,
        ),
        ("refused", Stage::Refused, true),
        ("ready", Stage::Ready, true),
        ("panics", Stage::Failed(importer::fault()), false),
    ];
    for (name, stage, reported) in cases {
        checked(&mut window, name);
        assert_eq!(window.stage, stage, "{name}");
        assert_eq!(
            window.report.is_some(),
            reported,
            "{name}: a report is shown"
        );
        assert_eq!(window.can_import(), name == "ready", "{name}");
        assert!(
            window.can_pick() && window.can_check(),
            "{name}: another save can be picked"
        );
    }
    checked(&mut window, "refused");
    let shown = window
        .report
        .as_ref()
        .expect("the refusal's report is shown");
    assert_eq!(shown.report.refusal, Some(Refusal::NoPlayer));
    assert!(shown.text.contains("The import is refused."));
    assert_eq!(
        importer::advice(&Refusal::NoPlayer),
        Some(importer::DAMAGED)
    );
    window.import(Some(Path::new("kjk saves")));
    assert_eq!(
        window.stage,
        Stage::Refused,
        "a refused save is never imported"
    );
    // Picking another save puts the report away.
    window.pick(index_of(&window, "ready"));
    assert!(window.report.is_none() && !window.can_import());
}

/// Import writes the checked save into kjk's saves folder and hands it to
/// the editor once, so the editor opens it. Without a saves folder, the
/// import stops and says how to choose one. A save that cannot be written
/// fails with the reason, and the report stays shown.
#[test]
fn import_window_imports_the_checked_save() {
    approved_tests::init_stage_plugins();
    let mut window = opened();
    checked(&mut window, "ready");
    window.import(None);
    assert_eq!(
        window.stage,
        Stage::Failed(Stop {
            why: "kjk's saves folder is not known, so the save cannot be written.".into(),
            advice: importer::NO_SAVES_FOLDER.into(),
        })
    );
    checked(&mut window, "ready");
    assert_eq!(
        window
            .report
            .as_ref()
            .and_then(|shown| shown.name.as_deref()),
        Some("ready (from KOTOR)")
    );
    window.import(Some(Path::new("kjk saves")));
    assert_eq!(window.stage, Stage::Importing);
    assert!(window.busy().is_some() && !window.can_pick() && !window.can_import());
    window.wait();
    let written = Written {
        id: "0007".into(),
        name: "ready (from KOTOR)".into(),
        root: PathBuf::from("kjk saves"),
        notes: Vec::new(),
    };
    assert_eq!(window.stage, Stage::Imported(written.clone()));
    assert_eq!(window.take_written(), Some(written));
    assert_eq!(window.take_written(), None, "the editor opens it once");
    assert!(!window.can_import(), "the same check is not imported twice");

    checked(&mut window, "unwritable");
    window.import(Some(Path::new("kjk saves")));
    window.wait();
    assert_eq!(
        window.stage,
        Stage::Failed(stop("The save could not be written."))
    );
    assert!(window.report.is_some(), "the report stays shown");
    assert_eq!(window.take_written(), None);
}

/// A folder or `.zip` the player chooses is read, and its saves go to the
/// top of the list with the first picked. A save already in the list is not
/// listed twice. A choice that holds no save leaves nothing picked.
#[test]
fn import_window_reads_a_chosen_save() {
    approved_tests::init_stage_plugins();
    let mut window = opened();
    window.choose(PathBuf::from("chosen.zip"));
    assert_eq!(window.stage, Stage::Reading);
    assert!(window.busy().is_some() && !window.can_pick());
    window.wait();
    assert_eq!(window.stage, Stage::Picked);
    assert_eq!(window.picked, Some(0));
    let names: Vec<&str> = window
        .saves
        .iter()
        .map(|found| found.folder.as_str())
        .collect();
    assert_eq!(names[..2], ["chosen.zip", "ready"]);
    assert_eq!(window.saves.len(), 7, "ready is listed once");
    window.choose(PathBuf::from("nothing"));
    window.wait();
    assert_eq!(window.stage, Stage::Choosing);
    assert_eq!(window.picked, None);
}

/// The editor's own steps on a fake macOS tree with no install of the
/// games: the discovery lists the save, and its check stops, saying that
/// kjk has not found the game and how to choose its folder. A `.zip` that
/// holds no save is listed with the reason and cannot be checked.
#[test]
fn import_window_without_an_install() {
    approved_tests::init_stage_plugins();
    let scratch = Scratch::new("no-install");
    let folder =
        "home/Library/Application Support/Knights of the Old Republic/saves/000002 - Game1";
    write_save(&scratch.at(folder), Game::Kotor1, 60);
    let around = Surroundings {
        platform: Platform::MacOs,
        home: Some(scratch.at("home")),
        vars: BTreeMap::new(),
        installs: Vec::new(),
        steam_libraries: Vec::new(),
    };
    let steps = Real::with(&vfs::Discovery::default(), around, None);
    let mut window = Importer::new(steps);
    window.wait();
    let names: Vec<&str> = window
        .saves
        .iter()
        .map(|found| found.folder.as_str())
        .collect();
    assert_eq!(names, ["000002 - Game1"]);
    assert!(window.places.iter().any(|place| place.exists
        && place.folder == scratch.at(folder).parent().expect("the saves folder")));
    window.pick(0);
    window.check();
    window.wait();
    let Stage::Stopped(stopped) = &window.stage else {
        panic!("the check stops without an install: {:?}", window.stage);
    };
    assert_eq!(
        stopped.why,
        "This is a KOTOR save, and kjk has not found KOTOR on this computer. kjk needs the game's own files to import a save of it."
    );
    assert!(
        stopped.advice.contains("\"Choose install…\""),
        "{}",
        stopped.advice
    );

    // The player chooses an install in the editor while the window is open.
    // The next check uses it. This install is an empty folder, so it does
    // not open.
    let root = scratch.at("empty install");
    std::fs::create_dir_all(&root).expect("the install folder is made");
    window.steps().use_discovery(&vfs::Discovery {
        installs: vec![vfs::Install {
            game: Game::Kotor1,
            root: root.clone(),
            data_root: root,
            source: vfs::Source::Env(Game::Kotor1.env_var()),
            store: vfs::Store::Unknown,
            markers: Vec::new(),
            workshop: false,
            ja_mod: None,
        }],
        refusals: Vec::new(),
    });
    window.check();
    window.wait();
    let Stage::Stopped(stopped) = &window.stage else {
        panic!("the check stops with an empty install: {:?}", window.stage);
    };
    assert!(
        stopped
            .why
            .starts_with("This is a KOTOR save, and kjk's install of KOTOR could not be read ("),
        "{}",
        stopped.why
    );

    std::fs::write(
        scratch.at("empty.zip"),
        zip_of("x", &[("readme.txt", b"hi".to_vec())]),
    )
    .expect("the zip writes");
    window.choose(scratch.at("empty.zip"));
    window.wait();
    assert_eq!(window.picked, Some(0));
    assert!(window.picked().is_some_and(|found| found.summary.is_err()));
    assert!(!window.can_check());
}
