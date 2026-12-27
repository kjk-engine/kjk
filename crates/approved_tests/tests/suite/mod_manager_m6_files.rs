//! Tests for the files of a mod that kjk Studio saves. A save never renames,
//! deletes or replaces a file that Studio did not change.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use fmt_odyssey::gff::Gff;
use level_data::cut::CutFile;
use record::{ModManifest, ModSource, check_level_files};
#[cfg(unix)]
use studio_core::Target;
use studio_core::git::{self, Kind};
use studio_core::project::TestPlayMode;
use studio_core::{Command, Edit, Editor, Project, journal, recover};

use crate::mod_manager_m1::{Temp, write_files};
#[cfg(unix)]
use crate::mod_manager_m6_studio::EmptyLevels;
use crate::mod_manager_m6_studio::{AREA, MANIFEST, by_hand, changed, files, open, wall, with};

const PROJECT_FILE: &str = ".kjk-studio/project.toml";
const LEVEL: &str = "areas/taris.toml";
const NONE: [&str; 0] = [];

const ONE_BOX: &str = r#"schema_version = 1
module = "taris"

[[box]]
name = "needs.wall"
centre = [1.0, 2.0, 0.0]
size = [1.0, 1.0, 1.0]
yaw = 0.0
"#;

const ONE_KIND: &str = r#"schema_version = 1

[[kind]]
texture = "plc_bed1"
on = "placeable"
lamp = false
"#;

const ONE_QUEST: &str = r#"record = "k1:override/jrl/global"

[fields.Categories]
add = [
  { Tag = "hunt", Name = { text = "The Hunt" }, Priority = 4, PlanetID = -1, PlotIndex = -1, EntryList = [{ ID = 10, Text = { text = "Go." }, End = 1, XP_Percentage = 0.0 }] },
]
"#;

const ONE_CUT: &str = r#"schema_version = 1
level = "maps/t1_fatal.bsp"
digest = "00000000000000000000000000000000000000000000000000000000000000aa"
rest = "rest" # the streets

[[room]]
name = "hall"

# The way in.
[[cut]]
room = "hall"
up = 10.0
down = 5.0
margin = 0.2
points = [[-5.0, -5.0, -1.0], [5.0, -5.0, -1.0], [5.0, 5.0, -1.0], [-5.0, 5.0, -1.0]]
"#;

fn read(folder: &Path, name: &str) -> String {
    fs::read_to_string(folder.join(name)).expect("reads a text file")
}

/// Saves `project` and returns what the save left alone and what the player is
/// told.
fn save(project: &Project) -> (Vec<String>, Vec<String>) {
    let left = project.save().expect("the save works");
    (left, project.known.take_notes())
}

/// The one line of `lines`, which has each of `parts`.
#[track_caller]
fn one_line(lines: &[String], parts: &[&str]) {
    assert_eq!(lines.len(), 1, "{lines:?}");
    for part in parts {
        assert!(lines[0].contains(part), "{part}: {lines:?}");
    }
}

/// The player removes the last entry of a file in Studio. The file goes, and
/// its capability goes from `mod.toml` with it. When another program changed
/// the file meanwhile, the file stays, and so does its capability.
#[test]
fn a_capability_stays_while_a_file_needs_it() {
    type Empty = fn(&mut Project);
    let cases: [(&str, &str, &str, Empty); 4] = [
        (LEVEL, ONE_BOX, "areas", |project| {
            project.area_file.boxes.clear();
        }),
        ("lighting/kinds.toml", ONE_KIND, "lighting", |project| {
            project.kinds.clear();
        }),
        ("records/quests.rec.toml", ONE_QUEST, "records", |project| {
            project.own_quest_tags.clear()
        }),
        ("ja/cuts/t1_fatal.toml", ONE_CUT, "ja_assets", |project| {
            project.cuts.clear();
        }),
    ];
    for (file, text, capability, empty) in cases {
        let plain = text
            .replace(" # the streets", "")
            .replace("# The way in.\n", "");
        for by_another in [true, false] {
            let what = format!("{file}, by another program: {by_another}");
            let temp = Temp::new(&format!("files-needs-{capability}-{by_another}"));
            let folder = temp.0.join("needs");
            let declares = format!("{capability} = true");
            let manifest = format!(
                "[mod]\nid = \"needs\"\nname = \"Needs\"\nversion = \"1\"\ngame = \"k1\"\n\
                 engine_api = \"0.4\"\n\n[capabilities]\n{declares}\n"
            );
            write_files(
                &folder,
                &[("mod.toml", manifest.as_bytes()), (file, plain.as_bytes())],
            );
            let mut project = open(&folder).expect(&what);
            let theirs = format!("{plain}# Theirs.\n");
            if by_another {
                fs::write(folder.join(file), &theirs).expect("another program writes");
            }
            empty(&mut project);
            let (left, _) = save(&project);

            assert_eq!(folder.join(file).exists(), by_another, "{what}: {left:?}");
            let manifest = read(&folder, "mod.toml");
            assert_eq!(
                manifest.contains(&declares),
                by_another,
                "{what}: {manifest}"
            );
            let manifest = ModManifest::from_toml(&manifest).expect(&what);
            let checked = check_level_files(&manifest, &ModSource::Dir(folder.clone()));
            assert!(checked.is_ok(), "{what}: {checked:?}");
            if by_another {
                one_line(&left, &[file, "Another program changed the file"]);
                assert_eq!(read(&folder, file), theirs);
            } else {
                assert_eq!(left, NONE, "{what}");
            }
        }
    }
}

/// A file with capital letters in its name gets a name in small letters only
/// when Studio writes it.
#[test]
fn only_a_file_that_studio_wrote_gets_a_name_in_small_letters() {
    let capital = "areas/TARIS.toml";
    for (by_another, in_studio, wanted) in [
        (false, false, capital),
        (true, true, capital),
        (true, false, capital),
        (false, true, LEVEL),
    ] {
        let what = format!("another program: {by_another}, Studio: {in_studio}");
        let temp = Temp::new(&format!("files-capital-{by_another}-{in_studio}"));
        let folder = by_hand(&temp);
        fs::rename(folder.join(LEVEL), folder.join(capital)).expect("renames the level");
        let mut project = open(&folder).expect(&what);
        if by_another {
            let theirs = AREA.replace("yaw = 30\n", "yaw = 45\n");
            fs::write(folder.join(capital), theirs).expect("another program writes");
        }
        let before = files(&folder);
        if in_studio {
            project.put_box(wall("by-hand.box-1"));
        }
        let (left, _) = save(&project);
        let after = files(&folder);
        let names = || after.keys().filter(|name| name.starts_with("areas/"));
        assert!(names().eq([wanted]), "{what}: {after:?}");
        if by_another && in_studio {
            one_line(&left, &[capital, "Another program changed the file"]);
        } else {
            assert_eq!(left, NONE, "{what}");
        }
        if wanted == capital {
            assert_eq!(changed(&before, &after), [PROJECT_FILE], "{what}");
        }
    }

    // On a disk that distinguishes between capital and small letters, another
    // program can make a second file with the name. Studio keeps both.
    let temp = Temp::new("files-capital-two");
    let folder = by_hand(&temp);
    fs::rename(folder.join(LEVEL), folder.join(capital)).expect("renames the level");
    if folder.join(LEVEL).exists() {
        return;
    }
    let mut project = open(&folder).expect("opens the mod");
    fs::write(folder.join(LEVEL), "theirs").expect("another program makes a file");
    let before = files(&folder);
    project.put_box(wall("by-hand.box-1"));
    let (left, _) = save(&project);
    one_line(&left, &[capital, LEVEL, "uppercase and lowercase letters"]);
    assert_eq!(changed(&before, &files(&folder)), [PROJECT_FILE]);
}

/// `mod.toml` follows the rule of every other file: Studio does not write over
/// the change of another program, and its own change stays unsaved until a
/// save writes it.
#[test]
fn studio_keeps_a_mod_toml_that_another_program_changed() {
    let temp = Temp::new("files-mod-toml");
    let folder = by_hand(&temp);
    let manifest = folder.join("mod.toml");
    let theirs = with(MANIFEST, &[("\"1.2.0\"", "\"9.0.0\"")]);
    let broken = "= broken\n".to_string();

    // Studio has nothing new for the file.
    let mut project = open(&folder).expect("opens the mod");
    fs::write(&manifest, &theirs).expect("another program writes");
    project.put_box(wall("by-hand.box-1"));
    assert_eq!(save(&project).0, NONE);
    assert_eq!(read(&folder, "mod.toml"), theirs);

    for text in [theirs, broken] {
        fs::write(&manifest, MANIFEST).expect("writes the mod.toml");
        let mut project = open(&folder).expect("opens the mod");
        fs::write(&manifest, &text).expect("another program writes");
        project.version = "2.0.0".to_string();
        let (left, _) = save(&project);
        one_line(&left, &["mod.toml", "Another program changed the file"]);
        assert_eq!(read(&folder, "mod.toml"), text);
        assert_eq!(project.saved_version().as_deref(), Some("1.2.0"));

        // The other program puts the file back, and the change is still there.
        fs::write(&manifest, MANIFEST).expect("another program writes");
        assert_eq!(save(&project).0, NONE);
        let wanted = with(MANIFEST, &[("\"1.2.0\"", "\"2.0.0\"")]);
        assert_eq!(read(&folder, "mod.toml"), wanted);
        assert_eq!(project.saved_version().as_deref(), Some("2.0.0"));
    }
}

/// Another program deletes a file while Studio has the project open. The file
/// stays deleted when nothing in it was changed in Studio, and Studio writes
/// it again, with its comments, when something was. The player is told once.
#[test]
fn a_deleted_file_comes_back_only_with_a_change_of_studio() {
    for in_studio in [false, true] {
        let temp = Temp::new(&format!("files-deleted-{in_studio}"));
        let folder = by_hand(&temp);
        let mut project = open(&folder).expect("opens the mod");
        fs::remove_file(folder.join(LEVEL)).expect("another program deletes the level");
        if in_studio {
            project.put_box(wall("by-hand.box-1"));
        }
        let (left, notes) = save(&project);
        assert_eq!(left, NONE);
        let said = match in_studio {
            true => "kjk Studio wrote the file again",
            false => "kjk Studio did not write the file again",
        };
        one_line(&notes, &["Another program deleted areas/taris.toml.", said]);
        assert_eq!(folder.join(LEVEL).exists(), in_studio);
        let manifest = read(&folder, "mod.toml");
        assert_eq!(manifest.contains("areas = true"), in_studio, "{manifest}");
        if in_studio {
            let text = read(&folder, LEVEL);
            assert!(text.contains("# The wall at the door."), "{text}");
            assert!(text.contains("by-hand.box-1"), "{text}");
        }
        assert_eq!(save(&project), (Vec::new(), Vec::new()));
    }
}

/// A file of cuts can have any name, and a save keeps the name and the
/// comments. The names of the folders can have capital letters.
#[test]
fn a_file_of_cuts_keeps_its_own_name() {
    let own = "JA/Cuts/My_Cuts.toml";
    let temp = Temp::new("files-cuts");
    let folder = by_hand(&temp);
    let manifest = with(
        MANIFEST,
        &[("areas = true\n", "areas = true\nja_assets = true\n")],
    );
    write_files(
        &folder,
        &[("mod.toml", manifest.as_bytes()), (own, ONE_CUT.as_bytes())],
    );
    let before = files(&folder);
    let mut project = open(&folder).expect("opens the mod");
    assert_eq!(save(&project), (Vec::new(), Vec::new()));
    assert_eq!(changed(&before, &files(&folder)), [PROJECT_FILE]);

    let cuts = project.cuts.get_mut("t1_fatal").expect("the cuts");
    cuts.cuts[0].up = 12.0;
    assert_eq!(save(&project), (Vec::new(), Vec::new()));
    assert_eq!(changed(&before, &files(&folder)), [PROJECT_FILE, own]);
    let wanted = with(ONE_CUT, &[("up = 10.0", "up = 12.0")]);
    assert_eq!(read(&folder, own), wanted);
}

/// Another program puts a link to a place outside into the mod while the mod is
/// open. Studio does not write into, replace or delete the link, or a file in a
/// linked folder. It names the link, and the change stays unsaved.
#[cfg(unix)]
#[test]
fn studio_never_writes_through_a_link() {
    use std::os::unix::fs::symlink;

    let edits: [fn(&mut Editor); 2] = [
        |editor| {
            editor
                .apply(Edit::AddBox(wall("needs.box-1")))
                .expect("adds a box");
        },
        |editor| {
            editor
                .apply(Edit::Delete(Target::Box(0)))
                .expect("removes the box");
        },
    ];
    // What becomes a link: a file, a folder, and a file that is not there.
    for (link, there) in [(LEVEL, true), ("areas", true), (LEVEL, false)] {
        for (number, edit) in edits.iter().enumerate() {
            if !there && number == 1 {
                continue;
            }
            let temp = Temp::new(&format!("files-link-{there}-{number}-{}", link.len()));
            let folder = by_hand(&temp);
            let level = folder.join(LEVEL);
            let elsewhere = temp.0.join("elsewhere");
            fs::write(&level, ONE_BOX).expect("writes the level");
            let project = Project::open_with(&folder, Some("taris"), &EmptyLevels);
            let mut editor = Editor::new(project.expect("opens the mod"));
            fs::rename(folder.join(link), &elsewhere).expect("moves it out of the mod");
            if !there {
                fs::remove_file(&elsewhere).expect("removes the level");
            }
            symlink(&elsewhere, folder.join(link)).expect("makes the link");
            let theirs = fs::read(&level).ok();

            edit(&mut editor);
            let left = editor.save().expect("saves the rest");
            one_line(
                &left,
                &[&format!("{link} is a link"), "never writes through one"],
            );
            assert!(editor.unsaved());
            assert!(folder.join(link).is_symlink(), "{link}");
            assert_eq!(fs::read(&level).ok(), theirs);
            // Without the level, no file of the mod needs `areas`.
            let wanted = match there {
                true => MANIFEST.to_string(),
                false => with(MANIFEST, &[("areas = true\n", "")]),
            };
            assert_eq!(read(&folder, "mod.toml"), wanted);
        }
    }

    // A script and mod.toml follow the same rule.
    let temp = Temp::new("files-link-script");
    let folder = by_hand(&temp);
    for name in ["override/k_hand.nss", "mod.toml"] {
        let elsewhere = temp.0.join("elsewhere");
        let mut project = open(&folder).expect("opens the mod");
        project.script("k_hand").expect("reads the script");
        fs::rename(folder.join(name), &elsewhere).expect("moves it out of the mod");
        symlink(&elsewhere, folder.join(name)).expect("makes the link");
        let theirs = read(&folder, name);
        project.version = "2.0.0".to_string();
        let left = match name {
            "mod.toml" => project.save(),
            _ => {
                let script = BTreeMap::from([("k_hand".to_string(), b"new".to_vec())]);
                project.save_scripts(&script)
            }
        };
        one_line(&left.expect("saves the rest"), &[name, "is a link"]);
        assert!(folder.join(name).is_symlink());
        assert_eq!(read(&folder, name), theirs);
        fs::remove_file(folder.join(name)).expect("removes the link");
        fs::rename(&elsewhere, folder.join(name)).expect("puts it back");
    }
}

/// A mod can come from anybody, and a link in Studio's own folder of the mod
/// can lead to any file of the computer. Studio does not open such a mod, and
/// the answer has nothing of that file.
#[cfg(unix)]
#[test]
fn a_link_in_studios_own_folder_shows_no_other_file() {
    const SECRET: &str = "a line that only the player reads";
    let temp = Temp::new("files-studio-link");
    let folder = by_hand(&temp);
    open(&folder).expect("opens the mod").save().expect("saves");
    let elsewhere = temp.0.join("elsewhere");
    fs::write(&elsewhere, SECRET).expect("writes a file outside the mod");
    for name in [PROJECT_FILE, ".kjk-studio/bake-levels.toml"] {
        let file = folder.join(name);
        let _ = fs::remove_file(&file);
        std::os::unix::fs::symlink(&elsewhere, &file).expect("makes the link");
        let why = open(&folder).map(drop).expect_err(name);
        assert!(why.contains(name) && why.contains("is a link"), "{why}");
        assert!(!why.contains(SECRET), "{why}");
        fs::remove_file(&file).expect("removes the link");
        open(&folder).expect("opens the mod without the link");
    }
}

/// Studio makes the copy of a bake in its own folder of the mod. It does not
/// make or delete anything there when a link leads to another folder.
#[cfg(unix)]
#[test]
fn a_kept_bake_does_not_go_through_a_link() {
    let temp = Temp::new("files-bake-link");
    let folder = by_hand(&temp);
    let (shown, elsewhere) = (temp.0.join("shown"), temp.0.join("elsewhere"));
    write_files(&shown, &[("lm0.klm", b"light")]);
    write_files(&elsewhere, &[("taris.new/mine.txt", b"mine")]);
    let link = folder.join(".kjk-studio/bakes");
    fs::create_dir_all(folder.join(".kjk-studio")).expect("makes Studio's folder");
    std::os::unix::fs::symlink(&elsewhere, &link).expect("makes the link");
    let before = files(&temp.0);
    let keep = || studio_core::project::keep_bake(&shown, &folder, "taris");
    let why = keep().expect_err("the link");
    assert!(why.contains(".kjk-studio/bakes is a link"), "{why}");
    assert_eq!(changed(&before, &files(&temp.0)), NONE);

    fs::remove_file(link).expect("removes the link");
    assert_eq!(keep(), Ok((folder.join("bakes/taris"), 1)));
    assert_eq!(read(&folder, "bakes/taris/lm0.klm"), "light");
}

/// Only `mod_files.rs` uses the files of a mod directly, because it checks
/// every link first. The other files of `studio_core` that use `std::fs` work
/// in other folders.
#[test]
fn studio_uses_the_files_of_a_mod_in_one_place() {
    const IN_OTHER_FOLDERS: [&str; 5] = [
        // The link folder of the AIs.
        "agent_link.rs",
        // Only the names and sizes of what a package will have.
        "export.rs",
        // The old project that Studio makes a mod of.
        "import.rs",
        // The profiles of the player.
        "launch.rs",
        // The recovery copies.
        "recover.rs",
    ];
    let sources = approved_tests::workspace().join("crates/studio_core/src");
    let direct: Vec<String> = (files(&sources).into_iter())
        .filter(|(_, text)| String::from_utf8_lossy(text).contains("std::fs"))
        .map(|(name, _)| name)
        .filter(|name| !IN_OTHER_FOLDERS.contains(&name.as_str()))
        .collect();
    assert_eq!(direct, ["mod_files.rs"]);
}

/// Another program changes `mod.toml` while Studio has a new script, whose
/// folder `mod.toml` must declare. The save writes every other file, and the
/// project stays unsaved until a save can write `mod.toml` too.
#[test]
fn a_save_without_mod_toml_is_not_a_whole_save() {
    let temp = Temp::new("files-half");
    let folder = by_hand(&temp);
    fs::remove_dir_all(folder.join("override")).expect("removes the folder");
    let without = with(MANIFEST, &[("assets = true\n", "")]);
    let write = |text: &str| fs::write(folder.join("mod.toml"), text).expect("writes the mod.toml");
    write(&without);
    let mut editor = Editor::new(open(&folder).expect("opens the mod"));
    editor
        .apply(Edit::AddBox(wall("by-hand.box-1")))
        .expect("adds a box");
    let theirs = format!("{without}# Theirs.\n");
    write(&theirs);
    let scripts = BTreeMap::from([("k_new".to_string(), b"void main() {}".to_vec())]);

    let left = editor.save_with(&scripts).expect("saves the rest");
    one_line(&left, &["mod.toml", "Another program changed the file"]);
    let why = studio_core::keep::all_saved(&left).expect_err("one file is left");
    assert!(why.contains("saved the other files"), "{why}");
    assert!(editor.unsaved());
    assert_eq!(read(&folder, "mod.toml"), theirs);
    assert!(read(&folder, LEVEL).contains("by-hand.box-1"));
    assert_eq!(read(&folder, "override/k_new.nss"), "void main() {}");

    write(&without);
    assert_eq!(editor.save_with(&scripts), Ok(Vec::new()));
    assert!(!editor.unsaved());
    assert!(read(&folder, "mod.toml").contains("assets = true"));
}

/// A mod that a person made in a text editor can have a quest whose tag Studio
/// does not allow for a new quest. Studio can still change that quest.
#[test]
fn a_quest_with_a_hyphen_in_its_tag_can_be_changed() {
    let name = "records/quests.rec.toml";
    let temp = Temp::new("files-hyphen");
    let folder = by_hand(&temp);
    let quest = with(ONE_QUEST, &[("\"hunt\"", "\"the-hunt\"")]);
    write_files(&folder, &[(name, quest.as_bytes())]);
    let mut editor = Editor::new(open(&folder).expect("opens the mod"));
    let mut journal = editor.project.templates[journal::NAME].clone();
    journal::set_entry(&mut journal.gff, "the-hunt", 20, "Run.", true).expect("adds an entry");
    for (tag, works) in [("the-hunt", true), ("another-one", false)] {
        let marked = editor.apply(Edit::MarkQuestOwned(tag.to_string()));
        assert_eq!(marked.is_ok(), works, "{tag}: {marked:?}");
    }
    let changed = Edit::SetTemplate {
        name: journal::NAME.to_string(),
        template: Box::new(journal),
    };
    editor.apply(changed).expect("changes the quest");
    assert_eq!(editor.save(), Ok(Vec::new()));
    let saved = read(&folder, name);
    for part in ["the-hunt", "Go.", "Run."] {
        assert!(saved.contains(part), "{part}: {saved}");
    }
}

/// A quest can name lines of the mod's `text/` files by their keys. Studio
/// shows the keys, and a save keeps them.
#[test]
fn a_quest_keeps_the_keys_of_its_texts() {
    let name = "records/quests.rec.toml";
    let quest = with(
        ONE_QUEST,
        &[
            ("{ text = \"The Hunt\" }", "{ strref = \"@needs.hunt\" }"),
            ("{ text = \"Go.\" }", "\"@needs.go\""),
        ],
    );
    let temp = Temp::new("files-text-key");
    let folder = by_hand(&temp);
    write_files(&folder, &[(name, quest.as_bytes())]);
    let mut project = open(&folder).expect("opens the mod");
    let journal = project.templates.get_mut(journal::NAME);
    let gff = &mut journal.expect("the journal").gff;
    let (_, title, entries) = journal::quest(gff, "hunt").expect("the quest");
    assert_eq!(title, "@needs.hunt");
    assert_eq!(entries, [(10, "@needs.go".to_string(), true)]);

    // The entry no longer closes the quest, and its text stays as it is.
    journal::set_entry(gff, "hunt", 10, "@needs.go", false).expect("changes the entry");
    let own = gff.clone();
    assert_eq!(save(&project), (Vec::new(), Vec::new()));
    let saved = read(&folder, name);
    for key in ["@needs.hunt", "@needs.go"] {
        assert!(saved.contains(&format!("\"{key}\"")), "{saved}");
    }
    let again = open(&folder).expect("opens the mod again");
    let quests = |gff: &Gff| journal::quest(gff, "hunt");
    assert_eq!(quests(&again.templates[journal::NAME].gff), quests(&own));

    // A new text takes the place of the key.
    let gff = &mut project.templates.get_mut(journal::NAME).expect("it").gff;
    journal::set_entry(gff, "hunt", 10, "Run.", false).expect("changes the text");
    assert_eq!(save(&project), (Vec::new(), Vec::new()));
    let saved = read(&folder, name);
    assert!(saved.contains("text = \"Run.\""), "{saved}");
    assert!(!saved.contains("@needs.go"), "{saved}");

    // A key that somebody writes into Studio is a key in the file too.
    let gff = &mut project.templates.get_mut(journal::NAME).expect("it").gff;
    journal::set_entry(gff, "hunt", 20, "@needs.end", true).expect("adds an entry");
    assert_eq!(save(&project), (Vec::new(), Vec::new()));
    let saved = read(&folder, name);
    assert!(saved.contains("strref = \"@needs.end\""), "{saved}");
}

/// A new script needs the capability for `override/`. A script whose file name
/// has capital letters stays one file.
#[test]
fn a_script_of_studio_is_one_file_that_the_mod_declares() {
    let temp = Temp::new("files-script");
    let folder = by_hand(&temp);
    fs::remove_dir_all(folder.join("override")).expect("removes the folder");
    let without = with(MANIFEST, &[("assets = true\n", "")]);
    fs::write(folder.join("mod.toml"), &without).expect("writes the mod.toml");
    let project = open(&folder).expect("opens the mod");
    let script = |text: &str| BTreeMap::from([("k_test".to_string(), text.as_bytes().to_vec())]);
    assert_eq!(
        project.save_scripts(&script("void main() {}")),
        Ok(Vec::new())
    );
    let manifest = read(&folder, "mod.toml");
    let declared = ModManifest::from_toml(&manifest).expect("a manifest");
    assert!(declared.capabilities.assets, "{manifest}");
    assert!(manifest.contains("# never change this"), "{manifest}");

    let folder = by_hand(&temp);
    let capital = folder.join("override/K_TEST.NSS");
    let small = folder.join("override/k_test.nss");
    if small.exists() {
        fs::remove_file(&small).expect("removes the script");
    }
    fs::write(&capital, "void main() { }").expect("writes the script");
    let project = open(&folder).expect("opens the mod");
    assert_eq!(
        project.script("k_test").as_deref(),
        Some(&b"void main() { }"[..])
    );
    let new = "void main() { int n; }";
    assert_eq!(project.save_scripts(&script(new)), Ok(Vec::new()));
    let after = files(&folder);
    let scripts: Vec<&String> = (after.keys())
        .filter(|name| name.to_ascii_lowercase().contains("k_test"))
        .collect();
    assert_eq!(scripts, ["override/k_test.nss"]);
    assert_eq!(after["override/k_test.nss"], new.as_bytes());
}

const DOOR: &str = "override/k_door.ncs";

/// The project of `folder` in an editor, with the compiled script `K_Door`
/// that came along with an object from another level.
fn with_door(folder: &Path) -> Editor {
    let mut editor = Editor::new(open(folder).expect("opens the mod"));
    bring_door(&mut editor);
    editor
}

fn bring_door(editor: &mut Editor) {
    let door = Edit::BringScript {
        name: "K_Door".to_string(),
        bytes: b"theirs".to_vec(),
    };
    editor.apply(door).expect("brings the script");
}

/// A script that came along from another level follows the rules of every other
/// file that Studio writes.
#[test]
fn a_script_from_another_level_follows_the_rules_for_files() {
    let door = |folder: &Path| fs::read(folder.join(DOOR)).ok();
    let undo_and_save = |editor: &mut Editor| {
        assert!(editor.undo());
        save(&editor.project)
    };

    // It gets a name in small letters, and the mod declares `assets`.
    let temp = Temp::new("files-brought");
    let folder = by_hand(&temp);
    let without = with(MANIFEST, &[("assets = true\n", "")]);
    fs::write(folder.join("mod.toml"), without).expect("writes the mod.toml");
    let mut editor = with_door(&folder);
    assert_eq!(save(&editor.project), (Vec::new(), Vec::new()));
    assert!(files(&folder).contains_key(DOOR));
    assert!(read(&folder, "mod.toml").contains("assets = true"));

    // After an undo, the next save deletes it. An object that needs it and that
    // comes before that save brings it again.
    assert!(!editor.project.script_goes("k_door"));
    assert!(editor.undo());
    assert!(editor.project.script_goes("K_Door"));
    bring_door(&mut editor);
    assert!(!editor.project.script_goes("k_door"));
    assert_eq!(save(&editor.project), (Vec::new(), Vec::new()));
    assert_eq!(door(&folder), Some(b"theirs".to_vec()));
    assert_eq!(undo_and_save(&mut editor), (Vec::new(), Vec::new()));
    assert_eq!(door(&folder), None);

    // Another program deletes it. It stays deleted, and the player is told once.
    assert!(editor.redo());
    assert_eq!(save(&editor.project), (Vec::new(), Vec::new()));
    fs::remove_file(folder.join(DOOR)).expect("another program deletes the script");
    let (left, notes) = save(&editor.project);
    assert_eq!(left, NONE);
    one_line(&notes, &[DOOR, "kjk Studio did not write the file again"]);
    assert_eq!(save(&editor.project), (Vec::new(), Vec::new()));
    assert_eq!(door(&folder), None);

    // Another program changes it. It stays, also after an undo.
    let temp = Temp::new("files-brought-changed");
    let folder = by_hand(&temp);
    let mut editor = with_door(&folder);
    assert_eq!(save(&editor.project), (Vec::new(), Vec::new()));
    fs::write(folder.join(DOOR), "mine").expect("another program writes");
    assert_eq!(save(&editor.project), (Vec::new(), Vec::new()));
    let (left, _) = undo_and_save(&mut editor);
    one_line(&left, &[DOOR, "Another program changed the file"]);
    assert_eq!(door(&folder), Some(b"mine".to_vec()));

    // Another program makes a script with the name first. Studio never deletes
    // it, and it keeps the capital letters in its name.
    let capital = "override/K_DOOR.ncs";
    let temp = Temp::new("files-brought-there");
    let folder = by_hand(&temp);
    let mut editor = with_door(&folder);
    fs::write(folder.join(capital), "mine").expect("another program writes");
    assert_eq!(save(&editor.project), (Vec::new(), Vec::new()));
    assert_eq!(undo_and_save(&mut editor), (Vec::new(), Vec::new()));
    assert_eq!(files(&folder)[capital], b"mine");
}

/// A script that came along from another level does not go through a link.
#[cfg(unix)]
#[test]
fn a_script_from_another_level_never_goes_through_a_link() {
    let temp = Temp::new("files-brought-link");
    let folder = by_hand(&temp);
    let elsewhere = temp.0.join("elsewhere");
    fs::write(&elsewhere, "mine").expect("writes the script");
    let mut editor = with_door(&folder);
    std::os::unix::fs::symlink(&elsewhere, folder.join(DOOR)).expect("makes the link");
    let left = editor.save().expect("saves the rest");
    one_line(&left, &[&format!("{DOOR} is a link")]);
    assert!(editor.unsaved());
    assert!(folder.join(DOOR).is_symlink());
    assert_eq!(fs::read(&elsewhere).ok(), Some(b"mine".to_vec()));
}

/// A person can write into Studio's own file too.
#[test]
fn a_save_keeps_the_comments_in_the_project_file() {
    let temp = Temp::new("files-project-file");
    let folder = by_hand(&temp);
    open(&folder).expect("opens the mod").save().expect("saves");
    let own = "# My project note\nnote = \"keep\"\n";
    let text = format!("{own}{}", read(&folder, PROJECT_FILE));
    fs::write(folder.join(PROJECT_FILE), &text).expect("writes the project file");
    let mut project = open(&folder).expect("opens the mod");
    project
        .set_test_play(TestPlayMode::BaseProfile("custom".to_string()))
        .expect("chooses a profile");
    project
        .switch_to("tatooine", || {
            Ok(("tatooine_area".to_string(), git::empty()))
        })
        .expect("adds a level");
    assert_eq!(save(&project), (Vec::new(), Vec::new()));
    let made = read(&folder, PROJECT_FILE);
    assert!(made.starts_with(own), "{made}");
    for part in ["base_profile = \"custom\"", "\"tatooine\"", "\"taris\""] {
        assert!(made.contains(part), "{made}");
    }
}

/// A mod with two levels, targets for the light of both, and cuts whose file
/// has a name of its own.
fn two_levels(temp: &Temp) -> PathBuf {
    let folder = by_hand(temp);
    let manifest = with(
        MANIFEST,
        &[("areas = true\n", "areas = true\nja_assets = true\n")],
    );
    let second = ONE_BOX.replace("\"taris\"", "\"tatooine\"");
    write_files(
        &folder,
        &[
            ("mod.toml", manifest.as_bytes()),
            ("areas/tatooine.toml", second.as_bytes()),
            ("ja/cuts/my_cuts.toml", ONE_CUT.as_bytes()),
        ],
    );
    folder
}

/// What only a save of every level has, for the test below.
fn rest(project: &Project) -> (usize, Option<f32>, Option<f32>) {
    let up = |cuts: &CutFile| cuts.cuts[0].up;
    (
        project.parked["tatooine"].area_file.boxes.len(),
        (project.parked_levels.get("tatooine")).and_then(|rooms| rooms.get("tatooine_a").copied()),
        project.cuts.get("t1_fatal").map(up),
    )
}

/// A recovery copy has the changes in every level, in the cuts and in the
/// scripts, and taking it is one undo step. Making one does not change what
/// the open project knows about its files.
#[test]
fn a_recovery_copy_has_everything_and_changes_nothing() {
    let temp = Temp::new("files-recovery");
    let folder = two_levels(&temp);
    let copy = temp.0.join("recovery/by-hand");
    let mut project = open(&folder).expect("opens the mod");
    let before = files(&folder);
    let second = project
        .parked
        .get_mut("tatooine")
        .expect("the second level");
    second.area_file.boxes.push(wall("needs.box-2"));
    let targets = BTreeMap::from([("tatooine_a".to_string(), 0.5)]);
    project
        .parked_levels
        .insert("tatooine".to_string(), targets);
    project.cuts.get_mut("t1_fatal").expect("the cuts").cuts[0].up = 12.0;
    project.version = "2.0.0".to_string();
    project.put_box(wall("by-hand.box-1"));
    let wanted = rest(&project);
    let drafts = BTreeMap::from([("k_new".to_string(), "void main() {}".to_string())]);
    recover::write(&copy, &project, &drafts).expect("writes the recovery copy");
    assert_eq!(changed(&before, &files(&folder)), NONE);
    for place in [copy.clone(), recover::beside(&copy, "new")] {
        let known = project.known.content(&place.join("mod.toml"));
        assert_eq!(known, None, "{}", place.display());
    }

    // The player starts Studio again and takes the copy.
    let mut editor = Editor::new(open(&folder).expect("opens the mod"));
    let first = rest(&editor.project);
    assert_ne!(first, wanted);
    let taken = recover::take(&copy, &folder, "taris", |_, _| None).expect("takes the copy");
    let command = Command::ReplaceRecovered {
        project: Box::new(taken.project),
        drafts: taken.drafts,
    };
    crate::mod_manager_m6_studio::window(&mut editor, vec![command]);
    assert_eq!(rest(&editor.project), wanted);
    assert!(editor.undo());
    assert_eq!(rest(&editor.project), first);
    assert!(editor.redo());
    assert_eq!(rest(&editor.project), wanted);
    assert_eq!(editor.drafts, drafts);

    // The save after that writes into the files that the mod has.
    assert_eq!(editor.save(), Ok(Vec::new()));
    let after = files(&folder);
    assert_eq!(
        changed(&before, &after),
        [
            ".kjk-studio/bake-levels.toml",
            PROJECT_FILE,
            LEVEL,
            "areas/tatooine.toml",
            "ja/cuts/my_cuts.toml",
        ]
    );
    assert!(read(&folder, LEVEL).contains("# The wall at the door."));

    // The open project still saves a change of mod.toml that the copy had too.
    assert_eq!(project.known.take_notes(), NONE);
    let again = open(&folder).expect("opens the mod");
    recover::write(&copy, &again, &BTreeMap::new()).expect("writes the recovery copy");
    let mut again = again;
    git::add(&mut again.git, Kind::Waypoint, "wp_new", [0.0; 3], 0.0);
    again.version = "2.0.0".to_string();
    assert_eq!(save(&again), (Vec::new(), Vec::new()));
    assert!(read(&folder, "mod.toml").contains("version = \"2.0.0\""));
    assert!(folder.join("override/taris_area.git").is_file());
}
