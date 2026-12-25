//! Tests for the folder of a mod, which its maker keeps in git and shares as it
//! is: the files that every mod has, the git repository that kjk starts without
//! the program `git`, and the forms in which another player can get the folder.
//! The real program `git` reads what kjk wrote. The tests at the end make mods
//! with `kjk mod new`, which only the `rig` feature links.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use mod_manager::fsio::WriteFolder;
use mod_manager::library;
use mod_manager::mod_folder::{self, About, Completed, Repository};
use record::ModManifest;
use vfs::Game;
use vfs::kjkm::{Compression, KjkmArchive};

use crate::mod_manager_m1::{Temp, add, kjk, write_files, zip_of};
use crate::mod_manager_m5_models::{BENCH, mod_toml, png};

/// The files that kjk adds to every mod.
const ADDED: [&str; 4] = ["README.md", "CHANGELOG.md", ".gitignore", ".gitattributes"];

/// Files that a maker has in the folder of a mod and that are not part of it.
const NOT_OF_THE_MOD: [(&str, &[u8]); 6] = [
    (".DS_Store", b"finder"),
    ("override/._table.2da", b"finder"),
    (".kjk-studio/debug/last.txt", b"studio"),
    ("dist/ours-1.0.0.kjkmod", b"an old package"),
    ("target/release/ours.wasm", b"a build"),
    ("TEMPLATE.md", b"# The template"),
];

/// The hash of the packages that `every_computer_packs_files_to_the_same_package`
/// makes.
const PACKAGES: &str = "b753723a6dc0207aa0823ff38ab419d7eca0e49d7244bd7f2d2fc37354ff8cb0";

/// Runs the program `git` in `dir`, without the settings of this computer.
fn git(dir: &Path, args: &[&str]) -> String {
    let mut command = Command::new("git");
    for name in ["GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE", "GIT_PREFIX"] {
        command.env_remove(name);
    }
    let output = command
        .current_dir(dir)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", dir.join("no-settings"))
        .args(["-c", "user.name=Mira", "-c", "user.email=mira@example.com"])
        .args(args)
        .output()
        .expect("the program git runs");
    let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
    let (out, errors) = (text(&output.stdout), text(&output.stderr));
    assert!(output.status.success(), "git {args:?}: {out}{errors}");
    out
}

/// Commits every file of the mod in `dir`.
fn commit_all(dir: &Path) {
    git(dir, &["add", "--all"]);
    git(
        dir,
        &["commit", "--quiet", "--message", "The first version"],
    );
}

/// Clones the repository `from` into the new folder `to`, with the settings
/// `settings` of the person who clones it.
fn clone(from: &Path, to: &Path, settings: &[&str]) {
    let [from, target] = [from, to].map(|path| path.to_string_lossy().into_owned());
    let folder = Path::new(&target).parent().expect("a folder above");
    let mut args = settings.to_vec();
    args.extend(["clone", "--quiet", &from, &target]);
    git(folder, &args);
}

/// Every file below `dir`, with its content.
fn tree(dir: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut found = BTreeMap::new();
    let mut folders = vec![dir.to_path_buf()];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(&folder).expect("a folder") {
            let path = entry.expect("an entry").path();
            if path.is_dir() {
                folders.push(path);
                continue;
            }
            let name = path.strip_prefix(dir).expect("a file below the folder");
            let name = name.to_string_lossy().replace('\\', "/");
            found.insert(name, fs::read(&path).expect("reads a file"));
        }
    }
    found
}

/// Adds to the mod in `dir` what every mod has.
fn complete(dir: &Path, git: bool) -> Completed {
    let manifest = ModManifest::from_file(&dir.join("mod.toml")).expect("a manifest");
    let folder = WriteFolder::at(dir).expect("a folder");
    mod_folder::complete(&folder, &About::of(dir, &manifest), git).expect("completes the mod")
}

/// A mod in `dir` that a person made by hand.
fn by_hand(dir: &Path, files: &[(&str, &[u8])]) {
    let manifest = mod_toml("ours", Game::Kotor2);
    write_files(dir, &[("mod.toml", manifest.as_bytes())]);
    write_files(dir, files);
}

/// The repository of a new mod is the one that `git init` makes on this
/// computer, with the branch `main` and without a commit. `git` can commit the
/// mod, push it and clone it.
#[test]
fn git_works_in_a_repository_that_kjk_started() {
    let temp = Temp::new("folder-git");
    let [ours, real, shared] = ["ours", "real", "shared"].map(|name| temp.0.join(name));
    by_hand(&ours, &[("override/a.2da", b"2DA V2.0\r\n")]);
    assert_eq!(complete(&ours, true).repository, Repository::Started);
    fs::create_dir(&real).expect("makes a folder");
    git(&real, &["init", "--quiet", "--initial-branch=main"]);
    for args in [
        &["config", "--local", "--list"][..],
        &["symbolic-ref", "HEAD"],
        &["count-objects"],
    ] {
        let lines = |dir: &Path| {
            let text = git(dir, args);
            let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
            lines.sort();
            lines
        };
        assert_eq!(lines(&ours), lines(&real), "{args:?}");
    }
    assert_eq!(git(&ours, &["remote"]), "");
    let new = git(&ours, &["status", "--porcelain", "--untracked-files=all"]);
    assert!(new.contains("?? mod.toml") && new.contains("?? override/a.2da"));
    commit_all(&ours);
    git(&ours, &["fsck", "--strict"]);

    fs::create_dir(&shared).expect("makes a folder");
    git(&shared, &["init", "--quiet", "--bare"]);
    let to = shared.to_string_lossy();
    git(&ours, &["push", "--quiet", &to, "main"]);
    let copy = temp.0.join("copy");
    clone(&shared, &copy, &["-c", "init.defaultBranch=main"]);
    git(&copy, &["checkout", "--quiet", "main"]);
    let files = |dir: &Path| {
        let mut files = tree(dir);
        files.retain(|name, _| !name.starts_with(".git/"));
        files
    };
    assert_eq!(files(&copy), files(&ours));
}

/// A mod in a folder of another repository gets no repository of its own. A
/// worktree and a submodule have a file `.git`, which counts too.
#[test]
fn a_mod_in_a_repository_gets_no_other_one() {
    let temp = Temp::new("folder-inside");
    for (name, above, wanted, want) in [
        ("folder", ".git/HEAD", true, Repository::Inside),
        ("file", ".git", true, Repository::Inside),
        ("not-wanted", "notes.txt", false, Repository::NotWanted),
        ("alone", "notes.txt", true, Repository::Started),
    ] {
        let root = temp.0.join(name);
        write_files(&root, &[(above, b"gitdir: elsewhere")]);
        let ours = root.join("mods/ours");
        by_hand(&ours, &[]);
        assert_eq!(complete(&ours, wanted).repository, want, "{name}");
        let started = want == Repository::Started;
        assert_eq!(ours.join(".git").exists(), started, "{name}");
    }
}

/// kjk adds only the files that a mod does not have, and it changes no file that
/// is there. The second time, it adds nothing.
#[test]
fn a_mod_gets_only_the_files_that_it_does_not_have() {
    let temp = Temp::new("folder-missing");
    for (n, (there, added)) in [
        (&[][..], &ADDED[..]),
        (&["Readme.txt"], &ADDED[1..]),
        (&["README", "changelog.md"], &ADDED[2..]),
        (&["readme.md", "CHANGELOG", ".gitignore"], &ADDED[3..]),
    ]
    .into_iter()
    .enumerate()
    {
        let ours = temp.0.join(n.to_string());
        by_hand(&ours, &[("override/a.2da", b"2DA V2.0")]);
        for name in there {
            write_files(&ours, &[(name, b"my own words")]);
        }
        let before = tree(&ours);
        let done = complete(&ours, false);
        assert_eq!(done.added, added, "{there:?}");
        let after = tree(&ours);
        assert_eq!(after.len(), before.len() + added.len(), "{there:?}");
        for (name, bytes) in &before {
            assert_eq!(after.get(name), Some(bytes), "{there:?}: {name}");
        }
        assert!(complete(&ours, false).added.is_empty(), "{there:?}");
        assert_eq!(tree(&ours), after, "{there:?}");
    }
}

/// The README of a mod that a person made by hand has the description from
/// `mod.toml` and a line for each folder of the mod.
#[test]
fn a_readme_describes_a_mod_that_a_person_made() {
    let temp = Temp::new("folder-readme");
    let ours = temp.0.join("ours");
    by_hand(&ours, &[("override/a.2da", b""), ("notes/plan.md", b"")]);
    let manifest = mod_toml("ours", Game::Kotor2);
    let described = "name = \"Ours\"\ndescription = \"Makes {{NAME}} better.\"";
    let manifest = manifest.replace("name = \"ours\"", described);
    write_files(&ours, &[("mod.toml", manifest.as_bytes())]);
    complete(&ours, false);
    let text = |name: &str| fs::read_to_string(ours.join(name)).expect("a file");
    let readme = text("README.md");
    assert!(readme.starts_with("# Ours\n\nMakes {{NAME}} better.\n"));
    for (words, there) in [
        ("| `override/` |", true),
        ("| `mod.toml` |", true),
        ("notes", false),
        ("template", false),
    ] {
        assert_eq!(readme.contains(words), there, "{words}: {readme}");
    }
    assert!(text("CHANGELOG.md").contains("## 1.0.0\n"));
}

/// The folder of a mod, a clone of it, a `.zip` file from GitHub, and a `.zip`
/// file that a person made with Finder or Explorer install as the same mod with
/// the same files. A clone on Windows, where git can change the ends of lines, is
/// the same mod too. One mod has a model and a picture that kjk converts, and the
/// other one has a module that the game runs.
#[test]
fn every_form_of_a_folder_installs_as_the_same_mod() {
    let picture = png(16, 16, 255);
    let [bench, code]: [&[(&str, &[u8])]; 2] = [
        &[
            ("models/bench.kjkmdl.toml", BENCH.as_bytes()),
            ("textures/bench_wood.png", &picture),
            ("override/table.2da", b"2DA V2.0\r\n\r\n"),
        ],
        &[
            ("wasm/src/lib.rs", b"// The code.\n"),
            ("wasm/Cargo.toml", b"[package]\n"),
            ("mod.wasm", b"\0asm\r\n\x01\0\0\0"),
        ],
    ];
    for (name, files) in [("bench", bench), ("code", code)] {
        let temp = Temp::new(&format!("forms-{name}"));
        let at = |name: &str| temp.0.join(name);
        let ours = at("ours");
        by_hand(&ours, files);
        complete(&ours, true);
        write_files(&ours, &NOT_OF_THE_MOD);
        if name == "code" {
            write_files(&ours, &[("wasm/target/release/ours.wasm", b"a build")]);
        }
        commit_all(&ours);
        assert_eq!(git(&ours, &["status", "--porcelain"]), "");

        clone(&ours, &at("clone"), &[]);
        clone(&ours, &at("windows"), &["-c", "core.autocrlf=true"]);
        let archive = |file: &str, folder: &str| -> PathBuf {
            let to = at(file).to_string_lossy().into_owned();
            let prefix = format!("--prefix={folder}/");
            git(
                &ours,
                &["archive", "--format=zip", &prefix, "-o", &to, "main"],
            );
            at(file)
        };
        let by_a_person = |file: &str, folder: &str, more: &[(&str, &[u8])]| {
            let all = tree(&ours);
            let named: Vec<(String, &[u8])> = (all.iter())
                .map(|(name, bytes)| (format!("{folder}{name}"), &bytes[..]))
                .collect();
            let named = named.iter().map(|(name, bytes)| (name.as_str(), *bytes));
            let entries: Vec<_> = named.chain(more.iter().copied()).collect();
            zip_of(&at(file), &entries);
            at(file)
        };
        let finder: &[(&str, &[u8])] = &[("__MACOSX/ours/._mod.toml", b"finder")];
        let forms = [
            ours.clone(),
            at("clone"),
            at("windows"),
            archive("download.zip", "ours-main"),
            archive("release.zip", "ours-1.0.0"),
            by_a_person("finder.zip", "ours/", finder),
            by_a_person("explorer.zip", "", &[]),
        ];
        let mut want: BTreeMap<String, Vec<u8>> = (files.iter())
            .map(|(name, bytes)| (name.to_string(), bytes.to_vec()))
            .collect();
        for name in ["mod.toml", "README.md", "CHANGELOG.md"] {
            want.insert(name.into(), fs::read(ours.join(name)).expect("a file"));
        }
        let mut digests = Vec::new();
        for (n, form) in forms.iter().enumerate() {
            let kjk = kjk(&format!("forms-{name}-{n}"));
            kjk.run(vec![add(form)]);
            assert_eq!(kjk.mods(), [("ours".to_string(), true)], "{form:?}");
            let entries = library::entries(kjk.paths()).expect("the library");
            let [entry] = entries.as_slice() else {
                panic!("{form:?}: {entries:?}");
            };
            let found = tree(&entry.content(kjk.paths()));
            assert_eq!(
                found.keys().collect::<Vec<_>>(),
                want.keys().collect::<Vec<_>>(),
                "{form:?}"
            );
            assert!(found == want, "{form:?} has a file with other bytes");
            digests.push(entry.digest.clone());
        }
        digests.dedup();
        assert_eq!(digests.len(), 1, "{name}");
    }
}

/// The same files make the same package on every computer, so a maker can compare
/// a package with one from a clone. The order of the files does not matter. The
/// test `every_computer_converts_to_the_same_bytes` is about converted files.
#[test]
fn every_computer_packs_files_to_the_same_package() {
    let lines: String = (0..4000_u32)
        .map(|n| format!("{}\t{}\n", n, n.wrapping_mul(2_654_435_761) >> 7))
        .collect();
    let mut files = vec![
        (
            "mod.toml".to_string(),
            mod_toml("ours", Game::Kotor2).into_bytes(),
        ),
        ("override/table.2da".to_string(), lines.into_bytes()),
        ("readme.md".to_string(), b"# Ours\r\n".to_vec()),
    ];
    for _ in 0..files.len() {
        files.rotate_left(1);
        let mut hash = blake3::Hasher::new();
        for compression in [Compression::Store, Compression::Deflate, Compression::Lz4] {
            let package = KjkmArchive::pack_entries(&files, compression);
            hash.update(&package.expect("packs the files"));
        }
        assert_eq!(hash.finalize().to_hex().as_str(), PACKAGES);
    }
}

/// `mod.toml` can name a licence and the address of a repository. Both are
/// short, and neither can have a sentence or a login in it.
#[test]
fn a_licence_and_a_repository_have_a_form() {
    let long = "a".repeat(200);
    let address = format!("https://github.com/{long}");
    for (key, value, fine) in [
        ("license", "MIT", true),
        ("license", "CC-BY-NC-4.0", true),
        ("license", "GPL-3.0-or-later", true),
        ("license", "", false),
        ("license", "...", false),
        ("license", "Ask the player for the password.", false),
        ("license", &long, false),
        ("repository", "https://github.com/mira/ours", true),
        ("repository", "https://codeberg.org/mira/ours.git", true),
        ("repository", "http://github.com/mira/ours", false),
        ("repository", "git@github.com:mira/ours.git", false),
        ("repository", "https://mira:secret@github.com/ours", false),
        ("repository", "https://github", false),
        ("repository", "https://github.com/mira/ours now", false),
        ("repository", &address, false),
    ] {
        let named = format!("engine_api = \"0.1\"\n{key} = {value:?}\n");
        let text = mod_toml("ours", Game::Kotor2).replace("engine_api = \"0.1\"\n", &named);
        let read = ModManifest::from_toml(&text);
        assert_eq!(read.is_ok(), fine, "{key} = {value:?}");
        let Ok(manifest) = read else { continue };
        let found = match key {
            "license" => manifest.license,
            _ => manifest.repository,
        };
        assert_eq!(found.as_deref(), Some(value));
    }
}

#[cfg(feature = "rig")]
mod made_with_kjk {
    use std::time::{Duration, SystemTime};

    use kjk::cli_mod::{OutputFormat, exec_check_with_discovery};
    use kjk::cli_mod_pkg::{PackCompression, exec_pack_with_discovery};
    use kjk::mod_guide::guide;
    use kjk::mod_making::init_mod;
    use kjk::mod_templates::{self, LESSON_FILE, ModTemplate, NewMod, NewlyMade, lesson_text};
    use mod_manager::{Caller, ErrorCode, access};
    use serde_json::{Value, json};
    use vfs::Discovery;

    use super::*;
    use crate::mod_manager_m5_safety::read;
    use crate::mod_manager_m5_templates::{Kind, called, plain, who};

    /// The parts of every README, in their order.
    const PARTS: [&str; 3] = ["## Install", "## How it is made", "## Change it"];

    /// The most lines of the README of a new mod.
    const README_LINES: usize = 40;

    /// Words that no file of a new mod has, because the files are the maker's.
    const NOT_THE_MAKERS: [&str; 5] = ["Claude", "Codex", "Gemini", "generated", "mod pack"];

    fn make(dir: &Path, kind: Kind, game: Game) -> NewlyMade {
        let new = NewMod {
            name: Some("Kylo's things"),
            git: true,
            ..plain(dir, kind, game)
        };
        mod_templates::make(&new, &|_, _| Default::default()).expect("makes the mod")
    }

    /// Checks the mod in `dir` on a computer without the games.
    fn check(dir: &Path) -> Value {
        let games = Discovery::default();
        read(&exec_check_with_discovery(dir, OutputFormat::Json, false, &games).1)
    }

    /// The warnings in the answer of [`check`]. Without the games, kjk also says
    /// that it could not compare the settings of a picture with theirs.
    fn warnings(checked: &Value) -> Vec<&Value> {
        let no_game = |warning: &&Value| warning.to_string().contains(" install was found");
        let all = checked["warnings"].as_array().expect("the warnings");
        all.iter().filter(|warning| !no_game(warning)).collect()
    }

    /// Packs the mod in `dir` on a computer without the games, and answers the
    /// bytes of the package.
    fn pack(dir: &Path) -> Vec<u8> {
        let games = Discovery::default();
        let (store, format) = (PackCompression::Deflate, OutputFormat::Json);
        let answer = read(&exec_pack_with_discovery(dir, None, store, None, format, &games).1);
        assert_eq!(answer["status"], "ok", "{answer}");
        let package = Path::new(answer["output"].as_str().expect("the package"));
        assert_eq!(package.parent(), Some(&*dir.join("dist")), "{answer}");
        fs::read(package).expect("reads the package")
    }

    /// The names between backticks in the first column of a table of `text`.
    fn table(text: &str) -> Vec<&str> {
        (text.lines())
            .filter_map(|line| line.strip_prefix("| `")?.split('`').next())
            .collect()
    }

    /// The folder of a new mod is ready for GitHub, for every template and every
    /// game. The README is about the mod, and it names every file of it. The
    /// lesson is in `TEMPLATE.md`, and the guide prints the same text. The check
    /// finds nothing. Checking and packing leave nothing new for git, and a clone
    /// makes the same package on a computer without the games.
    #[test]
    fn a_new_mod_is_ready_for_github() {
        approved_tests::init_stage_plugins();
        let temp = Temp::new("folder-new");
        for (template, kind) in ModTemplate::every() {
            for game in Game::ALL
                .into_iter()
                .filter(|game| template.supports(*game))
            {
                let what = called((template, kind), game);
                let [dir, copy, windows] =
                    ["", "-copy", "-windows"].map(|end| temp.0.join(format!("{what}{end}")));
                let made = make(&dir, (template, kind), game);
                assert_eq!(made.git, Repository::Started, "{what}");
                let text = |name: &str| fs::read_to_string(dir.join(name)).expect(name);
                let manifest = ModManifest::from_file(&dir.join("mod.toml")).expect("a manifest");
                assert!(manifest.authors.is_empty() && manifest.license.is_none());

                let (readme, lesson) = (text("README.md"), text(LESSON_FILE));
                let description = manifest.description.expect("a description");
                let start = format!("# Kylo's things\n\n{description}\n");
                assert!(readme.starts_with(&start), "{what}: {readme}");
                let parts: Vec<&str> = (readme.lines())
                    .filter(|line| line.starts_with("## "))
                    .collect();
                assert_eq!(parts, PARTS, "{what}");
                let lines = readme.lines().count();
                assert!(lines <= README_LINES, "{what}: {lines} lines");
                let own = |name: &&str| !ADDED.contains(name) && *name != LESSON_FILE;
                let mut named = table(&readme);
                let mut files: Vec<&str> = made.files.iter().map(|name| &name[..]).collect();
                files.retain(own);
                named.sort_unstable();
                files.sort_unstable();
                assert_eq!(named, files, "{what}");
                // The README names the template, and the command that shows the
                // mod or lets a person hear it.
                let of_kind = kind.map(|kind| format!(" (`{}`).", kind.as_str()));
                let from = format!(
                    "The mod was made from kjk's template `{}`{}",
                    template.as_str(),
                    of_kind.unwrap_or_else(String::new)
                );
                assert!(readme.contains(&from), "{what}: {readme}");
                let trial = match template {
                    _ if game == Game::JediAcademy => "",
                    ModTemplate::Look | ModTemplate::Texture => "kjk mod preview .",
                    ModTemplate::Music => "kjk mod try . --window",
                    _ => "kjk mod try .",
                };
                let mut shown = (readme.lines()).filter(|line| {
                    line.starts_with("kjk mod try") || line.starts_with("kjk mod preview")
                });
                let shown = shown.next().unwrap_or("");
                assert!(shown.starts_with(trial), "{what}: {readme}");
                assert_eq!(shown.is_empty(), trial.is_empty(), "{what}: {readme}");
                for name in &made.files {
                    let bytes = fs::read(dir.join(name)).expect("a file of the mod");
                    let text = String::from_utf8_lossy(&bytes);
                    let word = NOT_THE_MAKERS.iter().find(|word| text.contains(**word));
                    assert_eq!(word, None, "{what}: {name}");
                }
                let changes = text("CHANGELOG.md");
                assert!(changes.contains(&format!("## {}\n\n- ", manifest.version)));

                let printed = guide(Some("templates"), Some(made.lesson)).expect("the lesson");
                let printed = printed.text.trim().trim_start_matches('#');
                let own = mod_templates::lessons().find(|lesson| lesson.name == made.lesson);
                let own = own.expect("a lesson").text;
                assert_eq!(lesson, lesson_text(own, true), "{what}");
                assert_eq!(
                    printed,
                    lesson_text(own, false).trim().trim_start_matches('#')
                );

                let checked = check(&dir);
                assert_eq!(checked["status"], "ok", "{what}: {checked}");
                assert!(warnings(&checked).is_empty(), "{what}: {checked}");
                let notes = checked["notes"].as_array().expect("notes");
                assert_eq!(notes.len(), 1, "{what}: {notes:?}");
                assert!(notes[0].to_string().contains("`authors`"), "{what}");

                commit_all(&dir);
                let package = pack(&dir);
                check(&dir);
                assert_eq!(git(&dir, &["status", "--porcelain"]), "", "{what}");
                clone(&dir, &copy, &[]);
                clone(&dir, &windows, &["-c", "core.autocrlf=true"]);
                for copy in [&copy, &windows] {
                    assert!(pack(copy) == package, "{copy:?} makes another package");
                    assert!(warnings(&check(copy)).is_empty(), "{copy:?}");
                }
            }
        }
    }

    /// The check warns about a file that the README names and that the mod does
    /// not have. The warning has a code, the file and the line. A name in a block
    /// of code, a name with a place to fill in, a folder, and a file outside the
    /// folders of a mod are no such names.
    #[test]
    fn the_check_compares_the_readme_with_the_files() {
        approved_tests::init_stage_plugins();
        let temp = Temp::new("folder-names");
        for (n, (line, missing)) in [
            ("The table `override/a.2da` is new.", None),
            ("The table `Override/A.2DA` is new.", None),
            (
                "Two: `override/a.2da`, `override/b.2da`.",
                Some("override/b.2da"),
            ),
            (
                "| `textures/gone.png` | The paint. |",
                Some("textures/gone.png"),
            ),
            ("Write `textures/<name>.png`.", None),
            ("Every `override/*.nss` is a script.", None),
            ("Look at `docs/plan.md` and `override/`.", None),
            ("The number is `1.5/2.5`.", None),
            ("```\n`override/b.2da`\n```", None),
        ]
        .into_iter()
        .enumerate()
        {
            let ours = temp.0.join(n.to_string());
            by_hand(&ours, &[("override/a.2da", b"2DA V2.0\n\n\n")]);
            let readme = format!("# Ours\n\n{line}\n");
            write_files(&ours, &[("ReadMe.md", readme.as_bytes())]);
            let checked = check(&ours);
            assert_eq!(checked["status"], "ok", "{line}: {checked}");
            let found = checked["diagnostics"].as_array().expect("a list");
            let warnings = checked["warnings"].to_string();
            let Some(missing) = missing else {
                assert!(found.is_empty(), "{line}: {found:?}");
                assert!(!warnings.contains("KJK-M005"), "{line}: {warnings}");
                continue;
            };
            let [one] = found.as_slice() else {
                panic!("{line}: {found:?}");
            };
            assert_eq!(
                (&one["code"], &one["line"]),
                (&json!("KJK-M005"), &json!(3))
            );
            assert!(one["message"].to_string().contains(missing), "{one}");
            assert!(warnings.contains("ReadMe.md:3: KJK-M005"), "{warnings}");
        }
    }

    /// The check has notes about what a mod needs before a public release. They
    /// are no warnings, so a strict check passes with them.
    #[test]
    fn the_check_has_notes_for_a_release() {
        approved_tests::init_stage_plugins();
        let temp = Temp::new("folder-notes");
        let named = "authors = [\"Mira\"]\n";
        let shared = "authors = [\"Mira\"]\nredistributable = true\n";
        let licensed = "authors = [\"Mira\"]\nredistributable = true\nlicense = \"MIT\"\n";
        for (n, (lines, changes, want)) in [
            ("", None, &["`authors`", "no CHANGELOG.md"][..]),
            ("authors = [\" \"]\n", Some("## 1.0.0"), &["`authors`"]),
            (named, Some("## 1.0.0"), &[]),
            (named, Some("## [1.0.0] - 2026-01-31"), &[]),
            (named, Some("# v1.0.0"), &[]),
            (
                named,
                Some("## 0.9.0\n\nBefore 1.0.0"),
                &["no part about the version 1.0.0"],
            ),
            (
                named,
                Some("## 1.0.0-rc.1"),
                &["no part about the version 1.0.0"],
            ),
            (shared, Some("## 1.0.0"), &["no `license`"]),
            (licensed, Some("## 1.0.0"), &[]),
        ]
        .into_iter()
        .enumerate()
        {
            let ours = temp.0.join(n.to_string());
            let places = format!("engine_api = \"0.1\"\n{lines}");
            let manifest = mod_toml("ours", Game::Kotor2);
            let manifest = manifest.replace("engine_api = \"0.1\"\n", &places);
            write_files(&ours, &[("mod.toml", manifest.as_bytes())]);
            if let Some(changes) = changes {
                write_files(&ours, &[("CHANGELOG.md", changes.as_bytes())]);
            }
            let games = Discovery::default();
            let format = OutputFormat::Json;
            let (code, report) = exec_check_with_discovery(&ours, format, true, &games);
            assert_eq!(code, std::process::ExitCode::SUCCESS, "{report}");
            let report = read(&report);
            let notes = report["notes"].as_array().expect("notes");
            assert_eq!(notes.len(), want.len(), "{lines}{changes:?}: {notes:?}");
            for (note, words) in notes.iter().zip(want) {
                assert!(note.to_string().contains(words), "{note}: {words}");
            }
        }
        // A person reads one line about what the check found. It leaves out what
        // the mod does not have.
        for (template, game, found) in [
            (
                ModTemplate::Music,
                Game::Kotor2,
                "(KOTOR II, graphics and sound only): 0 warnings.",
            ),
            (
                ModTemplate::Code,
                Game::Kotor1,
                "(KOTOR, affects saves and co-op): 1 WASM hook, 0 warnings.",
            ),
            (
                ModTemplate::Rules,
                Game::JediAcademy,
                "(Jedi Academy, affects saves and co-op): 2 rule changes, 0 warnings.",
            ),
        ] {
            let name = called((template, None), game);
            let dir = temp.0.join(&name);
            make(&dir, (template, None), game);
            let (games, format) = (Discovery::default(), OutputFormat::Text);
            let said = exec_check_with_discovery(&dir, format, false, &games).1;
            let line = format!("OK: {name} v0.1.0 {found}");
            assert_eq!(said.lines().next(), Some(&line[..]), "{said}");
        }
    }

    /// The game runs the module of a mod with code, so a clone must have it. The
    /// check finds a module that is not there, one that is older than its source,
    /// and one in a folder that is not part of the mod.
    #[test]
    fn the_check_looks_for_the_module_of_the_code() {
        approved_tests::init_stage_plugins();
        let temp = Temp::new("folder-module");
        let old = SystemTime::now() - Duration::from_secs(3600);
        for (case, module, status, words) in [
            ("fine", "mod.wasm", "ok", ""),
            ("old", "mod.wasm", "ok", "older"),
            ("missing", "mod.wasm", "error", "mod.wasm"),
            ("target", "target/mod.wasm", "error", "not part of the mod"),
            ("dist", "dist/mod.wasm", "error", "not part of the mod"),
            (
                "crate",
                "wasm/target/mod.wasm",
                "error",
                "not part of the mod",
            ),
        ] {
            let ours = temp.0.join(case);
            make(&ours, (ModTemplate::Code, None), Game::Kotor2);
            let there = ours.join("mod.wasm");
            let manifest = fs::read_to_string(ours.join("mod.toml")).expect("a manifest");
            let manifest = manifest.replace("\"mod.wasm\"", &format!("{module:?}"));
            write_files(&ours, &[("mod.toml", manifest.as_bytes())]);
            match case {
                "missing" => fs::remove_file(&there).expect("removes the module"),
                "old" => (fs::File::options().write(true).open(&there))
                    .and_then(|file| file.set_modified(old))
                    .expect("makes the module older"),
                _ if module != "mod.wasm" => {
                    let bytes = fs::read(&there).expect("the module");
                    write_files(&ours, &[(module, &bytes)]);
                }
                _ => {}
            }
            // The check on a computer of an AI builds nothing.
            let kjk = kjk(&format!("folder-module-{case}"));
            let checked = kjk::mod_making::check_report(&kjk.service, &ours);
            assert_eq!(checked["status"], status, "{case}: {checked}");
            let said = [&checked["warnings"], &checked["error"]].map(Value::to_string);
            assert!(said.concat().contains(words), "{case}: {checked}");
            let quiet = checked["warnings"] == json!([]);
            assert_eq!(quiet, case != "old", "{case}: {checked}");
        }
    }

    /// `kjk mod init` completes a mod in My mods, in the Downloads folder and in
    /// a person's own folder. It leaves the library and kjk's other folders
    /// alone. An AI needs the permission of the player, and it may use only My
    /// mods and the Downloads folder.
    #[test]
    fn init_completes_the_mods_of_a_person() {
        let kjk = kjk("folder-init");
        let mine = kjk.paths().projects.join("mine");
        let other = kjk.temp.0.join("other");
        let loaded = kjk.download("loaded");
        let managed = kjk.paths().root.join("elsewhere/ours");
        for dir in [&mine, &other, &loaded, &managed] {
            by_hand(dir, &[]);
        }
        let person = who("You", Caller::Person);
        let ai = who("Claude", Caller::Ai);
        let allow = |mode| {
            access::change(kjk.paths(), access::Change::Mode(mode), Caller::Person)
                .expect("changes the mode");
        };
        allow(access::Mode::Off);
        let init = |named: &Path, who| init_mod(&kjk.service, named, true, who);
        let refused = init(&mine, &ai).expect_err("AI access is off");
        assert_eq!(refused.code, ErrorCode::AccessDisabled);
        assert!(!mine.join("README.md").exists());
        allow(access::Mode::Allow);
        let denied = init(&other, &ai).expect_err("a folder that is not for an AI");
        assert_eq!(denied.code, ErrorCode::PathDenied);
        for (named, who, added) in [
            (Path::new("mine"), &ai, &ADDED[..]),
            (Path::new("mine"), &person, &[]),
            (&loaded, &ai, &ADDED),
            (&loaded, &person, &[]),
            (&other, &person, &ADDED),
            (&other, &person, &[]),
        ] {
            let done = init(named, who).expect("completes the mod");
            assert_eq!(done.added, added, "{named:?}");
            let git = match added {
                [] => Repository::Inside,
                _ => Repository::Started,
            };
            assert_eq!(done.git, git, "{named:?}");
        }
        kjk.run(vec![add(&other)]);
        let entries = library::entries(kjk.paths()).expect("the library");
        for inside in [entries[0].content(kjk.paths()), managed] {
            let before = tree(&inside);
            let refused = init(&inside, &person).expect_err("a folder that kjk manages");
            assert_eq!(refused.code, ErrorCode::PathDenied);
            let why = "is in a folder that kjk manages, so kjk does not change it.";
            assert!(refused.message.ends_with(why), "{}", refused.message);
            assert_eq!(tree(&inside), before);
        }
    }
}
