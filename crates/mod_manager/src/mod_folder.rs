//! The files that the folder of every mod has beside the mod's own files, so
//! that a maker can keep the folder in git and share it as it is: `README.md`,
//! `CHANGELOG.md`, `.gitignore`, `.gitattributes` and an empty git repository.
//! `kjk mod new`, `kjk mod init` and kjk Studio make them with [`complete`].

use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::Path;

use record::{ModManifest, ModSource};
use serde::Serialize;
use vfs::Game;

use crate::fsio::{self, WriteFolder};
use crate::issues::{BOTH_GAMES_NAME, game_name};
use crate::projects::template_of;
use crate::{Error, ErrorCode, Result};

/// The folders that a mod can have, each with what its files do.
#[rustfmt::skip]
pub const FOLDERS: [(&str, &str); 25] = [
    ("areas", "Models, lights and other things that the mod adds to areas of the game."),
    ("audio", "Sounds for the mod's own displays."),
    ("bakes", "The light of areas, which kjk Studio computed."),
    ("ja", "Rooms of Jedi Academy that the mod's maps use."),
    ("lighting", "The kinds of lamps and their light."),
    ("lips", "How the lips of characters move when they speak."),
    ("maps", "New maps that are made from rooms of the game."),
    ("models", "Models."),
    ("modules", "Whole areas, as the game's own files have them."),
    ("movies", "Movies."),
    ("override", "Files with the names of the game's files, which replace those files, and scripts."),
    ("powers", "How kjk casts the mod's Force powers."),
    ("records", "Changes to the game's tables, items, characters and conversations."),
    ("rules", "The numbers of kjk's rules that the mod changes."),
    ("scripts", "Scripts that run when something happens in the game."),
    ("streammusic", "Music."),
    ("streamsounds", "Sound effects."),
    ("streamvoice", "Spoken lines."),
    ("streamwaves", "Spoken lines."),
    ("styles", "Lightsaber styles."),
    ("text", "The texts of the mod."),
    ("textures", "Pictures and their settings."),
    ("ui", "The colours and the layouts of the menus."),
    ("view_wasm", "The source of the code that changes what a player sees."),
    ("wasm", "The source of the mod's code."),
];

/// What `mod.toml` does, for the README of a mod.
const MANIFEST: (&str, &str) = (
    "mod.toml",
    "The name, the version and the maker of the mod, and what kjk loads from it.",
);

/// How a player installs a mod for KOTOR or KOTOR II.
const INSTALL: &str = "\
1. Download the mod as a `.zip` file. On GitHub, click **Code** and then **Download ZIP**.
2. Open **Mods** in the kjk launcher and click **Add**.
3. Choose the `.zip` file. You do not have to unpack it, but the unpacked folder works too.";

/// How a player installs a mod for Jedi Academy, for which the launcher has no
/// list of mods.
const INSTALL_JA: &str = "\
1. Download the mod as a `.zip` file and unpack it. On GitHub, click **Code** and then **Download ZIP**.
2. Make a text file with the name `my-profile.toml` beside the folder of the mod. Write these lines into it, with the name of the mod's folder after `path`:

   ```toml
   name = \"My profile\"
   game = \"ja\"
   [[layers]]
   name = \"mod\"
   kind = \"mod_folder\"
   path = \"the-folder-of-the-mod\"
   ```

3. Start the game with `kjk --profile my-profile.toml`.";

/// What the files that [`complete`] writes say about a mod.
#[derive(Clone, Debug)]
pub struct About {
    pub name: String,
    /// What the mod does, in one or two sentences. It is empty when its maker
    /// did not say it.
    pub description: String,
    pub game: Game,
    /// The mod is for KOTOR and KOTOR II alike (`ModManifest::any_game`).
    pub any_game: bool,
    pub version: String,
    /// How the maker made the mod, in one or two sentences.
    pub made: String,
    /// The files of the mod, without `mod.toml`, each with what it does.
    pub files: Vec<(String, String)>,
    /// The options with which `kjk mod try` shows the mod, such as
    /// `--give my_sword`. They can be empty.
    pub try_with: String,
    /// What a player also does to install the mod. It can be empty.
    pub install: String,
    /// How another person changes the mod, when the general answer is wrong
    /// for it.
    pub change: Option<String>,
    /// The line of `CHANGELOG.md` about the version.
    pub first: &'static str,
}

impl About {
    /// What kjk can say about the mod `manifest` in the folder `dir` from its
    /// files alone. A caller that knows more changes the fields.
    pub fn of(dir: &Path, manifest: &ModManifest) -> About {
        let there = names_in(dir);
        let folders = (FOLDERS.iter())
            .filter(|(name, _)| there.contains(*name))
            .map(|(name, what)| (format!("{name}/"), (*what).to_string()));
        let modules = (manifest.wasm.iter().map(|section| &section.module))
            .chain(manifest.view_wasm.iter().map(|section| &section.module))
            .map(|module| (module.clone(), "Code that the game runs.".to_string()));
        let made = match template_of(dir) {
            Some(template) => made_from(&template, None),
            None => "The mod has these files:".to_string(),
        };
        About {
            name: manifest.name.clone(),
            description: manifest.description.clone().unwrap_or_else(String::new),
            game: manifest.game,
            any_game: manifest.any_game,
            version: manifest.version.clone(),
            made,
            files: folders.chain(modules).collect(),
            try_with: String::new(),
            install: String::new(),
            change: None,
            first: "Added this list of changes.",
        }
    }

    /// The same for the mod in the folder `dir`, whose `mod.toml` it reads.
    pub fn at(dir: &Path) -> Result<About> {
        let manifest = (ModSource::Dir(dir.to_path_buf()).manifest())
            .map_err(|why| Error::new(ErrorCode::ModInvalid, why))?;
        Ok(About::of(dir, &manifest))
    }

    /// The files that [`complete`] adds, each with its text.
    fn files(&self) -> [(&'static str, String); 4] {
        let text = |text: &str| filled(text, |place| self.value(place));
        [
            (README, text(include_str!("../templates/README.md"))),
            (CHANGES, text(include_str!("../templates/CHANGELOG.md"))),
            (
                ".gitignore",
                include_str!("../templates/gitignore.txt").to_string(),
            ),
            (
                ".gitattributes",
                include_str!("../templates/gitattributes.txt").to_string(),
            ),
        ]
    }

    /// What goes into `{{place}}` of a file.
    fn value(&self, place: &str) -> Option<String> {
        Some(match place {
            "NAME" => self.name.clone(),
            // The next paragraph starts right after this place, so that a mod
            // without a description has no empty one.
            "DESCRIPTION" => match self.description.trim() {
                "" => String::new(),
                text => format!("{text}\n\n"),
            },
            "GAME_NAME" if self.any_game => BOTH_GAMES_NAME.to_string(),
            "GAME_NAME" => game_name(self.game).to_string(),
            "VERSION" => self.version.clone(),
            "MADE" => self.made.clone(),
            "FIRST" => self.first.to_string(),
            "INSTALL" => {
                let steps = match self.game {
                    Game::JediAcademy => INSTALL_JA,
                    _ => INSTALL,
                };
                let parts = [steps, &self.install].map(str::trim);
                parts.join("\n\n").trim_end().to_string()
            }
            "FILES" => {
                let last = (MANIFEST.0.to_string(), MANIFEST.1.to_string());
                let rows = self.files.iter().chain([&last]);
                let rows: Vec<String> = rows
                    .map(|(file, what)| format!("| `{file}` | {what} |"))
                    .collect();
                rows.join("\n")
            }
            "CHANGE" => self.change.clone().unwrap_or_else(|| self.how_to_change()),
            _ => return None,
        })
    }

    /// How another person changes the mod.
    fn how_to_change(&self) -> String {
        let has_code = |(file, _): &(String, String)| {
            let folder = file.split('/').next();
            folder.is_some_and(|name| name.ends_with("wasm") && file.contains('/'))
        };
        let build = ("kjk mod build .".to_string(), "`build` builds the code.");
        let check = (
            "kjk mod check .".to_string(),
            "`check` finds mistakes, and it names the file and the line.",
        );
        let steps = [
            (self.files.iter().any(has_code)).then_some(build),
            Some(check),
            self.trial(),
        ];
        let (commands, said): (Vec<String>, Vec<&str>) = steps.into_iter().flatten().unzip();
        // kjk Studio opens no mod for Jedi Academy.
        let how = match self.game {
            Game::JediAcademy => "Change the files of the mod in a text editor.",
            _ => "Open the folder of the mod in kjk Studio, or change its files in a text editor.",
        };
        format!(
            "{how} Write each change into `CHANGELOG.md`. These commands run in the folder of the mod:\n\n```sh\n{}\n```\n\n{} `kjk mod guide` describes every kind of file that a mod can have.",
            commands.join("\n"),
            said.join(" ")
        )
    }

    /// The command that shows the mod or lets a person hear it, and what the
    /// command does. kjk has none for a mod for Jedi Academy.
    fn trial(&self) -> Option<(String, &'static str)> {
        let only = |folders: &[&str]| {
            let folder = |file: &str| file.split('/').next().map(str::to_string);
            let mut files = self.files.iter().map(|(file, _)| folder(file));
            !self.files.is_empty()
                && files.all(|name| name.is_some_and(|name| folders.contains(&name.as_str())))
        };
        if self.game == Game::JediAcademy {
            return None;
        }
        if only(&["models", "textures"]) {
            return Some((
                "kjk mod preview .".to_string(),
                "`preview` draws the models and the textures of the mod.",
            ));
        }
        if only(&["streammusic"]) {
            return Some((
                "kjk mod try . --window".to_string(),
                "`try` starts a test game with the mod. This opens the game in a window, so that you can hear the music.",
            ));
        }
        let command = format!("kjk mod try . {}", self.try_with);
        Some((
            command.trim_end().to_string(),
            "`try` starts a test game with the mod and takes pictures.",
        ))
    }
}

/// How a mod from the template `template` was made, for its README. `kind` is
/// the kind of mod, for a template that makes several.
pub fn made_from(template: &str, kind: Option<&str>) -> String {
    let kind = kind.map_or_else(String::new, |kind| format!(" (`{kind}`)"));
    format!("The mod was made from kjk's template `{template}`{kind}.")
}

/// `text` with `value(PLACE)` for each `{{PLACE}}` in it. A place without a
/// value stays as it is, and a value is never filled in itself.
pub fn filled(text: &str, value: impl Fn(&str) -> Option<String>) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some((before, after)) = rest.split_once("{{") {
        out.push_str(before);
        let found = after.split_once("}}");
        match found.and_then(|(place, after)| Some((value(place)?, after))) {
            Some((value, after)) => {
                out.push_str(&value);
                rest = after;
            }
            None => {
                out.push_str("{{");
                rest = after;
            }
        }
    }
    out + rest
}

/// The documents about a mod, which its maker writes.
const README: &str = "README.md";
const CHANGES: &str = "CHANGELOG.md";

/// Whether the file `name` at the top of a mod's folder is its README or its
/// changelog.
pub(crate) fn is_document(name: &str) -> bool {
    [README, CHANGES].iter().any(|wanted| is(name, wanted))
}

/// Whether the file `name` is what a mod has as `wanted` ([`document`]).
fn is(name: &str, wanted: &str) -> bool {
    document(&BTreeSet::from([name.to_lowercase()]), wanted).is_some()
}

/// Copies the README and the changelog of `older`, the folder of an earlier
/// version of a mod, into the mod's new folder `folder`. `before` and `about`
/// say what kjk writes about the two versions.
///
/// A README that nobody changed stays behind, because [`complete`] writes a
/// new one. The changelog gets a part about the new version.
pub(crate) fn carry_documents(
    older: &Path,
    before: &About,
    folder: &WriteFolder,
    about: &About,
) -> Result<()> {
    let unchanged = |text: &str| before.files().iter().any(|(_, own)| own == text);
    for entry in fs::read_dir(older).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        // A link can lead to a file that is not a part of the mod.
        if !is_document(&name) || !entry.file_type().is_ok_and(|kind| kind.is_file()) {
            continue;
        }
        let Ok(text) = fs::read_to_string(entry.path()) else {
            continue;
        };
        let text = match is(&name, README) {
            true if unchanged(&text) => continue,
            true => text,
            false => with_version(&text, about),
        };
        (folder.write(&name, text.as_bytes()))
            .map_err(|error| Error::io(folder.path().join(&name).display(), error))?;
    }
    Ok(())
}

/// The changelog `text` with a part about the version of `about` above the
/// other parts.
fn with_version(text: &str, about: &About) -> String {
    let at = match text.starts_with("## ") {
        true => 0,
        false => text.find("\n## ").unwrap_or(text.len()),
    };
    let (title, parts) = text.split_at(at);
    let part = format!("## {}\n\n- {}", about.version, about.first);
    let mut all = vec![title.trim(), &part, parts.trim()];
    all.retain(|text| !text.is_empty());
    all.join("\n\n") + "\n"
}

/// What [`complete`] did about git.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Repository {
    /// kjk started a repository in the folder.
    Started,
    /// The folder is in a repository already.
    Inside,
    /// The caller wanted no repository.
    NotWanted,
}

impl Repository {
    /// What a person reads about it.
    pub fn said(self) -> &'static str {
        match self {
            Repository::Started => {
                "kjk started a git repository in the folder. Nothing is committed yet."
            }
            Repository::Inside => {
                "The folder is already in a git repository, so kjk did not start another one."
            }
            Repository::NotWanted => "kjk did not start a git repository.",
        }
    }
}

/// What [`complete`] added to a folder.
#[derive(Clone, Debug)]
pub struct Completed {
    /// The names of the new files.
    pub added: Vec<String>,
    pub repository: Repository,
}

/// Adds the files to the mod folder `folder` that every mod has and that are not
/// there yet, and starts a git repository in it when `git` is set and no
/// repository has the folder already. It changes no file that is there. A file
/// `readme.txt` counts as the `README.md` of the mod.
pub fn complete(folder: &WriteFolder, about: &About, git: bool) -> Result<Completed> {
    let dir = folder.path();
    let failed = |name: &str, error| Error::io(dir.join(name).display(), error);
    folder.make().map_err(|error| failed("", error))?;
    let there = names_in(dir);
    let mut added = Vec::new();
    for (name, text) in about.files() {
        if document(&there, name).is_some() {
            continue;
        }
        fsio::write_new(&dir.join(name), text.as_bytes()).map_err(|error| failed(name, error))?;
        added.push(name.to_string());
    }
    let repository = if !git {
        Repository::NotWanted
    } else if in_repository(dir) {
        Repository::Inside
    } else {
        start_repository(dir).map_err(|error| failed(".git", error))?;
        Repository::Started
    };
    Ok(Completed { added, repository })
}

/// The names of the files and folders in `dir`, in small letters.
pub fn names_in(dir: &Path) -> BTreeSet<String> {
    (fs::read_dir(dir).into_iter().flatten().flatten())
        .map(|entry| entry.file_name().to_string_lossy().to_lowercase())
        .collect()
}

/// The name in `there` ([`names_in`]) of the file that a mod has as `name`. A
/// document, such as `README.md`, can also end in `.txt` or have no ending.
pub fn document(there: &BTreeSet<String>, name: &str) -> Option<String> {
    let name = name.to_lowercase();
    let names = match name.strip_suffix(".md") {
        Some(stem) => vec![name.clone(), format!("{stem}.txt"), stem.to_string()],
        None => vec![name],
    };
    names.into_iter().find(|name| there.contains(name))
}

/// Whether the folder `dir`, or a folder above it, has a git repository. A
/// `.git` file counts too, because a worktree and a submodule have one.
fn in_repository(dir: &Path) -> bool {
    dir.ancestors()
        .any(|above| above.join(".git").symlink_metadata().is_ok())
}

/// Makes the folder `.git` of an empty repository in `dir`, with the branch
/// `main`. kjk writes the few files itself and does not start the program
/// `git`, because a player can have none, and because macOS opens a window when
/// the program is missing.
fn start_repository(dir: &Path) -> io::Result<()> {
    let git = dir.join(".git");
    fs::create_dir(&git)?;
    let made = (|| {
        for folder in ["objects/info", "objects/pack", "refs/heads", "refs/tags"] {
            fs::create_dir_all(git.join(folder))?;
        }
        fs::write(git.join("config"), config(&git))?;
        // Git sees a repository only when this file is there.
        fs::write(git.join("HEAD"), "ref: refs/heads/main\n")
    })();
    if made.is_err() {
        let _ = fs::remove_dir_all(&git);
    }
    made
}

/// The settings of a new repository, as `git init` writes them. They say what
/// the file system can do, and kjk tries that in the new folder `git`.
fn config(git: &Path) -> String {
    // Whether a file with the name `one` is there under the name `other` too.
    let same = |one: &str, other: &str| {
        let file = git.join(one);
        let found = fs::write(&file, "").is_ok() && git.join(other).exists();
        let _ = fs::remove_file(&file);
        found
    };
    let mut lines = vec![
        "[core]".to_string(),
        "\trepositoryformatversion = 0".to_string(),
        format!("\tfilemode = {}", keeps_modes(git)),
        "\tbare = false".to_string(),
        "\tlogallrefupdates = true".to_string(),
    ];
    if !makes_links(git) {
        lines.push("\tsymlinks = false".to_string());
    }
    if same("a-name", "A-NAME") {
        lines.push("\tignorecase = true".to_string());
    }
    // A letter with a mark is one character for most programs, and two for the
    // file system of a Mac.
    if cfg!(target_os = "macos") && same("\u{e4}", "a\u{308}") {
        lines.push("\tprecomposeunicode = true".to_string());
    }
    lines.join("\n") + "\n"
}

/// Whether the disk remembers which files are programs.
#[cfg(unix)]
fn keeps_modes(git: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    let file = git.join("a-mode");
    let mode = |wanted| {
        fs::set_permissions(&file, fs::Permissions::from_mode(wanted))?;
        Ok::<_, io::Error>(file.metadata()?.permissions().mode() & 0o100 != 0)
    };
    let kept =
        fs::write(&file, "").is_ok() && matches!((mode(0o744), mode(0o644)), (Ok(true), Ok(false)));
    let _ = fs::remove_file(&file);
    kept
}

/// Whether the disk has symbolic links.
#[cfg(unix)]
fn makes_links(git: &Path) -> bool {
    let link = git.join("a-link");
    let made = std::os::unix::fs::symlink("config", &link).is_ok();
    let _ = fs::remove_file(&link);
    made
}

/// Windows has no mark for programs.
#[cfg(not(unix))]
fn keeps_modes(_: &Path) -> bool {
    false
}

/// On Windows, only some players may make symbolic links, and git makes none
/// without a setting for them.
#[cfg(not(unix))]
fn makes_links(_: &Path) -> bool {
    false
}
