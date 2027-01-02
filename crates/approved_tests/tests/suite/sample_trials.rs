//! The trials of the samples (`samples/trials`): their profiles and their console commands. The
//! trials themselves need a game, and a person looks at their pictures.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use vfs::Game;
use vfs::profile::{LayerKind, Profile};

/// The mod that `kjk mod new` makes for this trial, so the repository does not have it.
const MADE: &str = "my-ship";

fn files_that_end_in(ending: &str) -> Vec<PathBuf> {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples/trials");
    let files = fs::read_dir(&folder).expect("the folder of the trials");
    let files = files.map(|file| file.expect("a file").path());
    let mut files: Vec<PathBuf> = files
        .filter(|file| file.extension().is_some_and(|own| own == ending))
        .collect();
    files.sort();
    files
}

fn named(file: &Path) -> String {
    let name = file.file_stem().and_then(|name| name.to_str());
    name.expect("a name").to_string()
}

#[test]
fn every_trial_has_a_profile_with_its_mod() {
    let profiles = files_that_end_in("toml");
    let names = |files: &[PathBuf]| files.iter().map(|file| named(file)).collect::<Vec<_>>();
    assert_eq!(names(&profiles), names(&files_that_end_in("txt")));
    for file in &profiles {
        let profile = Profile::from_file(file).expect("a profile");
        assert_eq!(profile.game, Game::Kotor2, "{}", file.display());
        let mods = profile.layers.iter();
        let mods: Vec<_> = mods
            .filter(|one| one.kind == LayerKind::ModFolder)
            .collect();
        let [only] = mods[..] else {
            panic!("{} has {} mods", file.display(), mods.len());
        };
        let path = only.path.as_ref().expect("the folder of a mod");
        let folder = file.parent().expect("a folder").join(path);
        let is_there = folder.join("mod.toml").is_file();
        assert!(is_there || only.name == MADE, "{}", folder.display());
    }
}

/// Each line is a command that exists, and the page says what each picture has to show.
#[test]
fn the_commands_of_the_trials_exist() {
    let page = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples/trials/README.md");
    let page = fs::read_to_string(page).expect("the page of the trials");
    for file in files_that_end_in("txt") {
        let script = fs::read_to_string(&file).expect("a script");
        let mut pictures = BTreeSet::new();
        for line in script.lines() {
            let words: Vec<&str> = line.split_whitespace().collect();
            match words[..] {
                ["wait", "world"] | ["quit"] | ["ui", _, ..] => {}
                ["wait", time] => {
                    let time = time.strip_suffix("ms").or(time.strip_suffix('s'));
                    let number = time.and_then(|time| time.parse::<u32>().ok());
                    assert!(number.is_some(), "{}: {line}", file.display());
                }
                ["screenshot", name] => {
                    assert!(pictures.insert(name), "{}: {line} twice", file.display());
                    let is_told = page.contains(&format!("`{name}`"));
                    let is_between = page.contains("`6-flies-on` to `9-flies-on`")
                        && name.ends_with("-flies-on");
                    assert!(is_told || is_between, "{}: {line}", file.display());
                }
                ["dump", name] => assert!(pictures.contains(name), "{}: {line}", file.display()),
                _ => assert_eq!(commands::check(line), Ok(()), "{}", file.display()),
            }
        }
        assert!(pictures.len() >= 5, "{}", file.display());
        assert_eq!(script.lines().last(), Some("quit"), "{}", file.display());
    }
}
