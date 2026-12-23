//! Tests for milestone M6 of the mod manager: kjk Studio opens every mod in
//! My mods, and a save loses nothing of a mod that somebody else made.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command as Process;

use fmt_odyssey::gff::Gff;
use kjk::mod_templates::{self, ModTemplate};
use kjk::model_numbers::Taken;
use level_data::area::{BoxRole, CollisionBox};
use mod_manager::projects;
use studio_core::toml_merge::merged;
use studio_core::{
    Command, CommandBus, CommandSource, Edit, Editor, Look, Project, Stock, Target, recover,
};
use vfs::Game;

use crate::mod_manager_m1::{Temp, kjk, write_files};
use crate::mod_manager_m5_templates::plain;
use crate::studio_editor::studio_bin;

/// A game whose levels have no objects.
pub(crate) struct EmptyLevels;

impl Stock for EmptyLevels {
    fn level(&self, module: &str) -> Result<(String, Gff), String> {
        Ok((format!("{module}_area"), studio_core::git::empty()))
    }

    fn module_of(&self, area: &str) -> Option<String> {
        area.strip_suffix("_area").map(str::to_string)
    }

    fn first(&self) -> String {
        "first".to_string()
    }
}

pub(crate) fn open(folder: &Path) -> Result<Project, String> {
    Project::open_with(folder, None, &EmptyLevels)
}

/// Every file of `folder` with what it has.
pub(crate) fn files(folder: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut found = BTreeMap::new();
    let mut folders = vec![folder.to_path_buf()];
    while let Some(next) = folders.pop() {
        for entry in fs::read_dir(next).expect("reads a folder").flatten() {
            let path = entry.path();
            if path.is_dir() {
                folders.push(path);
                continue;
            }
            let name = path.strip_prefix(folder).expect("a file of the folder");
            let name = name.to_string_lossy().replace('\\', "/");
            found.insert(name, fs::read(&path).expect("reads a file"));
        }
    }
    found
}

/// The files that are not the same in `before` and `after`.
pub(crate) fn changed(
    before: &BTreeMap<String, Vec<u8>>,
    after: &BTreeMap<String, Vec<u8>>,
) -> Vec<String> {
    let mut names: Vec<&String> = before.keys().chain(after.keys()).collect();
    names.sort();
    names.dedup();
    names.retain(|name| before.get(*name) != after.get(*name));
    names.into_iter().cloned().collect()
}

/// Studio opens a new mod of every template that has a level, a conversation,
/// an item or a quest, and a save without a change adds only Studio's own
/// file. It says of the other templates that it has nothing to show. `my_mods`
/// says the same of each mod.
#[test]
fn studio_opens_a_mod_of_every_template_and_a_save_keeps_its_files() {
    const SHOWN: [&str; 7] = [
        "area",
        "armor",
        "conversation",
        "item",
        "quest",
        "saber",
        "studio",
    ];
    let kjk = kjk("studio-templates");
    let my_mods = &kjk.paths().projects;
    fs::create_dir_all(my_mods).expect("makes My mods");
    let every = ModTemplate::every();
    for (template, kind) in every {
        for game in [Game::Kotor1, Game::Kotor2] {
            let kind_name = kind.map_or("usual", |kind| kind.as_str());
            let what = format!("{}-{kind_name}-{}", template.as_str(), game.key());
            let dir = my_mods.join(&what);
            mod_templates::make(&plain(&dir, (template, kind), game), &|_, _| {
                Taken::default()
            })
            .expect(&what);
            let before = files(&dir);
            let look = Look::of(&dir).expect(&what);
            let shown = SHOWN.contains(&template.as_str());
            assert_eq!(look.nothing().is_none(), shown, "{what}: {look:?}");
            let listed = |what: &str| {
                let rows = projects::my_mods(kjk.paths());
                let row = rows.into_iter().find(|row| row.folder.ends_with(what));
                row.expect("the mod is in My mods").studio
            };
            assert_eq!(listed(&what), shown, "{what}");
            if !shown {
                let why = look.nothing().expect("the reason");
                assert!(why.contains("nothing to show") && why.contains(&look.name));
                continue;
            }

            let project = open(&dir).unwrap_or_else(|why| panic!("{what}: {why}"));
            assert_eq!(project.notes, Vec::<String>::new(), "{what}");
            assert_eq!(
                changed(&before, &files(&dir)),
                Vec::<String>::new(),
                "{what}"
            );
            assert_eq!(project.save(), Ok(Vec::new()), "{what}");
            let after = files(&dir);
            assert_eq!(
                changed(&before, &after),
                [".kjk-studio/project.toml"],
                "{what}"
            );
            assert!(listed(&what), "{what}");
            let again = open(&dir).expect("opens again");
            assert_eq!(again, project, "{what}");
            assert_eq!(again.save(), Ok(Vec::new()), "{what}");
            assert_eq!(
                changed(&after, &files(&dir)),
                Vec::<String>::new(),
                "{what}"
            );
        }
    }
}

pub(crate) const MANIFEST: &str = r#"# The mod of a person who writes TOML by hand.
[mod]
id = "by-hand" # never change this
name = "By hand"
version = "1.2.0"
game = "k1"
engine_api = "0.4"
authors = ["Ann", "Ben"]
description = "Boxes."

[requires]
mods = ["other-mod"]

[order]
after = ["third-mod"] # so that the walls stay

[capabilities]
records = true
assets = true
areas = true
"#;

pub(crate) const AREA: &str = r#"schema_version = 1
module = "taris"

# The wall at the door.
[[box]]
name = "by-hand.wall" # used by the script
centre = [1, 2.50, 0]
size = [1.0, 1.0, 1.0]
yaw = 0.0
role = "solid"

# The old crate.
[[prop]]
name = "by-hand.crate"
source = "kotor"
model = "plc_footlker"
position = [3.0, 4.0, 0.0]
yaw = 30
scale = 1.0
solid = false

# The new crate stands on the left.
[[prop]]
name = "by-hand.crate-2"
source = "kotor"
model = "plc_footlker"
position = [5.0, 4.0, 0.0]
yaw = 30.0
scale = 1.0
solid = false
"#;

const RECORDS: &str = "# Numbers from the wiki.\nrecord = \"k1:override/uti/g_w_blstrpstl001\"\n\n\
                       [fields]\nCost = 12\n";

/// A mod that a person made without Studio.
pub(crate) fn by_hand(temp: &Temp) -> PathBuf {
    let folder = temp.0.join("by-hand");
    write_files(
        &folder,
        &[
            ("mod.toml", MANIFEST.as_bytes()),
            ("README.md", b"Read me."),
            ("areas/taris.toml", AREA.as_bytes()),
            ("records/item.rec.toml", RECORDS.as_bytes()),
            ("rules/combat.toml", b"# kept\n"),
            ("code/by_hand.wasm", b"\0asm"),
            ("override/w_new_001.mdl", b"a model"),
            ("override/k_hand.nss", b"void main() {}"),
            ("notes/ideas.txt", b"More walls."),
        ],
    );
    folder
}

pub(crate) fn wall(name: &str) -> CollisionBox {
    CollisionBox {
        name: name.to_string(),
        centre: [7.0, 7.0, 0.0],
        size: [1.0, 1.0, 1.0],
        yaw: 0.0,
        role: BoxRole::Solid,
    }
}

pub(crate) fn window(editor: &mut Editor, commands: Vec<Command>) {
    let mut bus = CommandBus::default();
    for command in commands {
        bus.dispatch(editor, CommandSource::Window, command)
            .expect("the command works");
    }
}

/// `text` with each change of `changes`, whose old text it has once.
pub(crate) fn with(text: &str, changes: &[(&str, &str)]) -> String {
    changes.iter().fold(text.to_string(), |text, (old, new)| {
        assert_eq!(text.matches(old).count(), 1, "{old}");
        text.replace(old, new)
    })
}

/// A change in Studio reaches only the lines that it is about. The comments,
/// the way that the person wrote numbers, the fields that Studio does not
/// show, and every other file stay.
#[test]
fn a_change_in_studio_keeps_the_rest_of_a_mod_made_by_hand() {
    let temp = Temp::new("studio-by-hand");
    let folder = by_hand(&temp);
    let before = files(&folder);
    let mut project = open(&folder).expect("opens the mod");
    project.description = Some("Boxes and walls.".to_string());
    let mut editor = Editor::new(project);
    window(
        &mut editor,
        vec![
            Command::Edit(Edit::Move(Target::Box(0), [1.0, 2.5, 4.0])),
            Command::Edit(Edit::Delete(Target::Prop(0))),
            Command::Edit(Edit::AddBox(wall("by-hand.box-1"))),
            Command::Save,
        ],
    );
    let after = files(&folder);
    assert_eq!(
        changed(&before, &after),
        [".kjk-studio/project.toml", "areas/taris.toml", "mod.toml"]
    );
    let text = |name: &str| String::from_utf8(after[name].clone()).expect("a text file");
    assert_eq!(
        text("mod.toml"),
        with(MANIFEST, &[("\"Boxes.\"", "\"Boxes and walls.\"")])
    );
    let crate_1 = &AREA[AREA.find("[[prop]]").expect("a prop")
        ..AREA.find("\n# The new crate").expect("the second prop")];
    let new = "role = \"solid\"\n\n[[box]]\nname = \"by-hand.box-1\"\ncentre = [7.0, 7.0, 0.0]\n\
               size = [1.0, 1.0, 1.0]\nyaw = 0.0\n";
    let wanted = with(
        AREA,
        &[
            ("[1, 2.50, 0]", "[1, 2.50, 4.0]"),
            (crate_1, ""),
            ("role = \"solid\"\n", new),
        ],
    );
    assert_eq!(text("areas/taris.toml"), wanted);
}

/// Studio does not write into a file that another program changed while the
/// project was open, does not delete it, and names it. It writes the others.
#[test]
fn studio_leaves_a_file_alone_that_another_program_changed() {
    let temp = Temp::new("studio-meanwhile");
    let folder = by_hand(&temp);
    let file = folder.join("areas/taris.toml");
    let theirs = AREA.replace("yaw = 30\n", "yaw = 45\n");
    let edits = [
        Edit::AddBox(wall("by-hand.box-1")),
        Edit::Delete(Target::Box(0)),
    ];
    for edit in edits {
        fs::write(&file, AREA).expect("writes the level");
        let mut editor = Editor::new(open(&folder).expect("opens the mod"));
        fs::write(&file, &theirs).expect("another program writes the level");
        window(&mut editor, vec![Command::Edit(edit)]);
        editor.project.description = Some("New.".to_string());
        let left = editor.project.save().expect("saves the rest");
        assert_eq!(left.len(), 1, "{left:?}");
        assert!(
            left[0].starts_with("kjk Studio did not change areas/taris.toml."),
            "{left:?}"
        );
        assert!(
            left[0].contains("Another program changed the file"),
            "{left:?}"
        );
        assert_eq!(fs::read_to_string(&file).expect("the level"), theirs);
        let manifest = fs::read_to_string(folder.join("mod.toml")).expect("the mod.toml");
        assert!(manifest.contains("description = \"New.\""), "{manifest}");
        fs::write(folder.join("mod.toml"), MANIFEST).expect("writes the mod.toml");
    }

    // A file that another program made has no place for Studio's level.
    fs::write(&file, &theirs).expect("writes the level");
    let mut project = open(&folder).expect("opens the mod");
    fs::write(folder.join("areas/other.toml"), b"theirs").expect("another program makes a file");
    project
        .switch_to("other", || {
            Ok(("other_area".to_string(), studio_core::git::empty()))
        })
        .expect("adds a level");
    project.put_box(wall("by-hand.box-1"));
    let left = project.save().expect("saves the rest");
    assert_eq!(left.len(), 1, "{left:?}");
    assert!(
        left[0].contains("Another program created the file"),
        "{left:?}"
    );
    assert_eq!(
        fs::read(folder.join("areas/other.toml")).expect("their file"),
        b"theirs"
    );
}

/// A mod with a damaged file does not open, and the reason names the file. A
/// mod with a damaged file of one level opens without that level, and a note
/// names the file. Studio writes nothing into the mod.
#[test]
fn studio_names_the_damaged_file_of_a_mod() {
    let temp = Temp::new("studio-damaged");
    let folder = by_hand(&temp);
    for (file, opens) in [
        ("mod.toml", false),
        ("areas/taris.toml", true),
        ("records/quests.rec.toml", false),
        ("lighting/kinds.toml", false),
        ("override/a.dlg", false),
    ] {
        let path = folder.join(file);
        let had = fs::read(&path).ok();
        write_files(&folder, &[(file, b"= broken")]);
        let before = files(&folder);
        let opened = open(&folder).map(|project| project.notes);
        let said = match (opened, opens) {
            (Ok(notes), true) => notes.join(" "),
            (Err(why), false) => why,
            (opened, _) => panic!("{file}: {opened:?}"),
        };
        let (_, name) = file.rsplit_once('/').unwrap_or(("", file));
        assert!(said.contains(name), "{file}: {said}");
        assert_eq!(files(&folder), before, "{file}");
        match had {
            Some(had) => fs::write(&path, had).expect("restores the file"),
            None => fs::remove_file(&path).expect("removes the file"),
        }
    }
}

/// Studio cannot show a level whose file has a mistake, and it opens the mod
/// without that level. A save keeps every file of the level, also after the
/// person added the level to the project again.
#[test]
fn a_save_keeps_the_files_of_a_level_that_studio_cannot_show() {
    let temp = Temp::new("studio-kept-level");
    let folder = by_hand(&temp);
    let level = "areas/taris.toml";
    let broken = with(AREA, &[("yaw = 0.0\n", "")]);
    let objects = studio_core::git::empty();
    write_files(
        &folder,
        &[
            (level, broken.as_bytes()),
            ("override/taris_area.git", &objects.write()),
        ],
    );
    let before = files(&folder);
    let mut project = open(&folder).expect("opens the mod");
    assert!(
        project.notes[0].contains("has no yaw"),
        "{:?}",
        project.notes
    );
    assert_eq!(project.save(), Ok(Vec::new()));
    let only_ours = [".kjk-studio/project.toml"];
    assert_eq!(changed(&before, &files(&folder)), only_ours);

    project
        .switch_to("taris", || Ok(("taris_area".to_string(), objects.clone())))
        .expect("adds the level");
    project.put_box(wall("by-hand.box-1"));
    let left = project.save().expect("saves the rest");
    assert_eq!(changed(&before, &files(&folder)), only_ours, "{left:?}");
    assert!(
        left.iter()
            .any(|why| why.contains(level) && why.contains("has no yaw")),
        "{left:?}"
    );
}

/// A compiled script that comes along with an object from another level waits
/// in Studio's memory until a save. An undo takes it out of the project, and
/// the recovery copy has it. The mod's own script of the same name stays.
#[test]
fn a_script_from_another_level_waits_for_the_save() {
    let temp = Temp::new("studio-brought");
    let folder = by_hand(&temp);
    write_files(&folder, &[("override/k_own.ncs", b"mine")]);
    let before = files(&folder);
    let mut editor = Editor::new(open(&folder).expect("opens the mod"));
    let bring = |name: &str| {
        Command::Edit(Edit::BringScript {
            name: name.to_string(),
            bytes: b"theirs".to_vec(),
        })
    };
    window(&mut editor, vec![bring("K_Door"), bring("k_own")]);
    let script = |project: &Project, name: &str| project.compiled_script(name);
    assert_eq!(script(&editor.project, "k_door"), Some(b"theirs".to_vec()));
    assert_eq!(script(&editor.project, "K_OWN"), Some(b"mine".to_vec()));
    assert_eq!(files(&folder), before, "only a save writes the scripts");

    assert!(editor.undo() && editor.undo());
    assert_eq!(script(&editor.project, "k_door"), None);
    assert!(editor.redo() && editor.redo());

    // Studio stops here, and the next start reads the recovery copy.
    let copy = temp.0.join("recovery");
    recover::write(&copy, &editor.project, &BTreeMap::new()).expect("writes the copy");
    assert_eq!(files(&folder), before, "the copy is another folder");
    let taken = recover::take(&copy, &folder, "taris", |_, _| None).expect("reads the copy");
    assert_eq!(taken.project.brought, editor.project.brought);

    window(&mut editor, vec![Command::Save]);
    let after = files(&folder);
    assert_eq!(
        changed(&before, &after),
        [".kjk-studio/project.toml", "override/k_door.ncs"]
    );
    assert_eq!(after["override/k_door.ncs"], b"theirs");

    let no_name = editor.apply(Edit::BringScript {
        name: "../k_door".to_string(),
        bytes: Vec::new(),
    });
    assert!(no_name.is_err(), "{no_name:?}");
}

/// `merged` puts only the difference into a file, and refuses a change that
/// would lose a comment.
#[test]
fn only_the_difference_goes_into_a_toml_file() {
    let cases = [
        // What the file has, Studio's text before, Studio's text after, and
        // the wanted text or a part of the reason.
        (
            "a = 1 # one\nb = 2\n",
            "a = 1\nb = 2\n",
            "a = 3\nb = 2\n",
            Ok("a = 3 # one\nb = 2\n"),
        ),
        (
            "other = 9\na = 1\n",
            "a = 1\n",
            "a = 1\nc = 4\n",
            Ok("other = 9\na = 1\nc = 4\n"),
        ),
        (
            "a = 1\r\nb = 2\r\n",
            "b = 2\n",
            "b = 5\n",
            Ok("a = 1\r\nb = 5\r\n"),
        ),
        (
            "\u{feff}b = 2\n",
            "b = 2\n",
            "b = 5\n",
            Ok("\u{feff}b = 5\n"),
        ),
        (
            "list = [\n  { ID = 1, x = 0.10 }, # first\n  { ID = 2, x = 2 },\n]\n",
            "list = [{ ID = 1, x = 0.1 }, { ID = 2, x = 2 }]\n",
            "list = [{ ID = 1, x = 0.1 }, { ID = 2, x = 3 }]\n",
            Ok("list = [\n  { ID = 1, x = 0.10 }, # first\n  { ID = 2, x = 3 },\n]\n"),
        ),
        // A table in a table, and one value in the place of a table.
        (
            "[a.b]\nx = 1 # one\ny = \"@k\" # key\n",
            "[a.b]\nx = 1\ny = { s = \"@k\" }\n",
            "[a.b]\nx = 2\ny = { t = \"T\" }\n",
            Ok("[a.b]\nx = 2 # one\ny = { t = \"T\" } # key\n"),
        ),
        // A comment inside a removed row goes with it, and one before it stays.
        (
            "# about all\n[[p]]\nname = \"a\" # why\n[[p.q]]\nx = 1 # one\n",
            "[[p]]\nname = \"a\"\n[[p.q]]\nx = 1\n",
            "",
            Ok("# about all\n"),
        ),
        (
            "list = [\n  # about both\n  1,\n]\n",
            "list = [1]\n",
            "list = [1, 2]\n",
            Err("# about both"),
        ),
        // The same for a list between brackets.
        (
            "list = [\n  # about both\n  { name = \"a\" },\n]\n",
            "list = [{ name = \"a\" }]\n",
            "",
            Ok("list = [\n  # about both\n]\n"),
        ),
        // A row with a new name keeps the rest of what it has.
        (
            "[[p]]\nname = \"a\" # why\nown = 1\nx = 2\n",
            "[[p]]\nname = \"a\"\nx = 2\n",
            "[[p]]\nname = \"b\"\nx = 2\n",
            Ok("[[p]]\nname = \"b\" # why\nown = 1\nx = 2\n"),
        ),
        (
            "q = [\n  { Tag = \"a\", own = 1, x = 2 }, # why\n]\n",
            "q = [{ Tag = \"a\", x = 2 }]\n",
            "q = [{ Tag = \"b\", x = 3 }]\n",
            Ok("q = [\n  { Tag = \"b\", own = 1, x = 3 }, # why\n]\n"),
        ),
        // A text between three quotes that ends with a quote of its own.
        (
            "[[p]]\na = \"\"\"say \"no\"\"\"\" # why\n",
            "[[p]]\na = \"say \\\"no\\\"\"\n",
            "",
            Ok(""),
        ),
        ("a = [\n", "a = 1\n", "a = 2\n", Err("not valid TOML")),
        ("a.b = 1\n", "a = 1\n", "a = 2\n", Err("a: ")),
        (
            "[[p]]\nname = \"a\"\n[[p]]\nname = \"b\"\n",
            "[[p]]\nname = \"a\"\n",
            "[[p]]\nname = \"c\"\n",
            Err("a row that kjk Studio does not read"),
        ),
    ];
    for (disk, old, new, wanted) in cases {
        let made = merged(disk, old, new, None);
        match (&made, wanted) {
            (Ok(made), Ok(wanted)) => assert_eq!(made, wanted),
            (Err(why), Err(part)) => assert!(why.contains(part), "{why}"),
            _ => panic!("{disk:?}: {made:?}"),
        }
    }
    let two = "[[records]]\nrecord = \"k1:a/b\"\nx = 1 # one\n\n[[records]]\nrecord = \"k1:c/d\"\n";
    let made = merged(two, "x = 1\n", "x = 2\n", Some("k1:A/B")).expect("changes the record");
    assert_eq!(made, two.replace("x = 1", "x = 2"));
    let one = "record = \"k1:c/d\"\n";
    let why = merged(one, "", "x = 2\n", Some("k1:a/b")).expect_err("no room");
    assert!(why.contains("room for only one record"), "{why}");
}

/// The profile of a test play names the project's folder, and the game reads a
/// relative path there from the folder of the profile.
#[test]
fn a_project_knows_the_whole_path_of_its_folder() {
    let relative = std::path::PathBuf::from("made-here");
    let project = Project::new(
        "made-here",
        "Made Here",
        relative.clone(),
        "k1",
        "m",
        "m",
        studio_core::git::empty(),
    )
    .expect("a project");
    let whole = std::env::current_dir()
        .expect("the current folder")
        .join(relative);
    assert_eq!(project.folder, whole);
}

/// A project of the first version of Studio, which was no mod.
pub(crate) fn old_project(temp: &Temp) -> PathBuf {
    let old = temp.0.join("old");
    write_files(
        &old,
        &[
            (
                "project.toml",
                b"name = \"Old\"\ngame = \"k1\"\nmodule = \"danm13\"\narea = \"danm13\"\n",
            ),
            ("danm13.git", &studio_core::git::empty().write()),
        ],
    );
    old
}

/// Makes a mod in `home/studio/projects` from the old project `old`. The result
/// is whether that worked, and what Studio wrote about it.
pub(crate) fn import(temp: &Temp, old: &Path) -> (bool, String) {
    let out = Process::new(studio_bin())
        .env("KJK_HOME", temp.0.join("home"))
        .env_remove("KJK_STUDIO_PROJECTS")
        .arg("import")
        .arg(old)
        .output()
        .expect("starts Studio");
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

/// Every new mod of Studio goes into a folder that has no mod.
#[test]
fn an_old_project_never_takes_the_place_of_a_mod() {
    let temp = Temp::new("studio-import");
    let old = old_project(&temp);
    let (worked, said) = import(&temp, &old);
    assert!(worked, "{said}");
    let folder = temp.0.join("home/studio/projects/old");
    let manifest = folder.join("mod.toml");
    let made = fs::read_to_string(&manifest).expect("the mod");
    fs::write(&manifest, format!("{made}# The player's own line.\n")).expect("writes the mod");
    let before = files(&folder);
    let (worked, said) = import(&temp, &old);
    assert!(!worked && said.contains("already has a mod"), "{said}");
    assert_eq!(changed(&before, &files(&folder)), Vec::<String>::new());
}

/// `kjk-studio <folder>` opens the mod in that folder, whoever made it. A mod
/// that has nothing for Studio is an error with the reason.
#[test]
fn kjk_studio_opens_the_mod_of_a_folder() {
    let temp = Temp::new("studio-folder");
    let studio = |folder: &Path, commands: &str| {
        let out = Process::new(studio_bin())
            .current_dir(&temp.0)
            .env("KJK_HOME", temp.0.join("home"))
            .arg(folder)
            .args(["--headless", "--cmds", commands])
            .output()
            .expect("starts Studio");
        (
            out.status.success(),
            String::from_utf8_lossy(&out.stderr).into_owned(),
        )
    };
    let folder = by_hand(&temp);
    let area = folder.join("areas/course.toml");
    fs::rename(folder.join("areas/taris.toml"), &area).expect("renames the level");
    let course = AREA.replace("\"taris\"", "\"course\"");
    fs::write(&area, &course).expect("writes the level");
    let before = files(&folder);
    let (worked, said) = studio(&folder, "quit");
    assert!(worked, "{said}");
    assert_eq!(changed(&before, &files(&folder)), Vec::<String>::new());
    let (worked, said) = studio(&folder, "edit box 0 4 0.5 2 2 1; edit save; quit");
    assert!(worked, "{said}");
    assert_eq!(
        changed(&before, &files(&folder)),
        [".kjk-studio/project.toml", "areas/course.toml"]
    );
    let made = fs::read_to_string(&area).expect("the level");
    assert!(
        made.contains("by-hand.box-1") && made.contains("# The wall at the door."),
        "{made}"
    );

    let rules = temp.0.join("rules-only");
    let manifest = with(
        MANIFEST,
        &[
            ("records = true\n", "rules = true\n"),
            ("areas = true\n", ""),
        ],
    );
    write_files(
        &rules,
        &[("mod.toml", manifest.as_bytes()), ("rules/a.toml", b"")],
    );
    for (folder, reason) in [
        (rules, "nothing to show of the mod"),
        (temp.0.join("nowhere"), "mod.toml"),
    ] {
        let (worked, said) = studio(&folder, "quit");
        assert!(!worked && said.contains(reason), "{said}");
    }
}
