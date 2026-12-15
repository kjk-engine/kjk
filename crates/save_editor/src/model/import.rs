//! A save of the original KOTOR or KOTOR 2 imported as a kjk save, without
//! a window (`docs/vanilla-save-import-plan.md`). The command line
//! `kjk-save-editor --import` runs it (`run`). The editor's import window
//! (`model::importer`) runs its two steps on their own: `check` when the
//! player checks a save, and `build` with `save_import::build::write` when
//! the player imports it.
//!
//! The import reads the original save, translates it with kjk's install of
//! its game (`save_import::translate`), builds and checks a kjk save from
//! the translation (`save_import::build`), and writes it as a new save in
//! kjk's saves folder. It never writes into the original save's folder.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use fmt_odyssey::save::VanillaSave;
use save_import::build::{self, Built, Editor, Failure};
use save_import::{Install, Report, Translation};
use vfs::Game;

/// What the command line asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// The editor's window.
    Window,
    /// The usage, printed.
    Help,
    /// An import, printed.
    Import(Options),
}

/// What `--import` is given.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Options {
    /// The original save: its folder, or a `.zip` that holds one.
    pub save: PathBuf,
    /// The kjk saves folder to write into, instead of kjk's own.
    pub saves: Option<PathBuf>,
    /// Build and check the save, and write nothing.
    pub check: bool,
    /// A file to write the import's report into, as text.
    pub report: Option<PathBuf>,
}

/// The command line's usage.
pub const USAGE: &str = "\
usage: kjk-save-editor [--help]
       kjk-save-editor --import <save folder or .zip> [--saves <folder>] [--check] [--report <file>]

Without options, the save editor opens its window. It finds kjk's saves and
the games' installs by itself.

--import reads a save of the original KOTOR or KOTOR 2 and writes it as a
new kjk save. The save is a save's folder, such as \"000002 - Game1\", or a
.zip file that holds one. The original save is only read. The import opens
no window.

  --saves <folder>   Write the new save into this kjk saves folder instead
                     of kjk's own.
  --check            Build and check the new save, and write nothing.
  --report <file>    Also write the import's report into this file.

The exit code is 0 when the import succeeded, 1 when it was refused or a
check failed, and 2 when the command line is wrong.";

/// The command `args` (the program's arguments, after its name) ask for,
/// or what is wrong with them.
pub fn parse(args: &[OsString]) -> Result<Command, String> {
    let mut options = Options::default();
    let (mut import, mut help) = (false, false);
    let mut rest = args.iter();
    let value = |name: &str, next: Option<&OsString>| {
        next.map(PathBuf::from)
            .ok_or(format!("{name} needs a value"))
    };
    while let Some(arg) = rest.next() {
        match arg.to_str() {
            Some("--help" | "-h") => help = true,
            Some("--import") => {
                import = true;
                options.save = value("--import", rest.next())?;
            }
            Some("--saves") => options.saves = Some(value("--saves", rest.next())?),
            Some("--report") => options.report = Some(value("--report", rest.next())?),
            Some("--check") => options.check = true,
            _ => return Err(format!("unknown option {}", arg.to_string_lossy())),
        }
    }
    let import_only = options.saves.is_some() || options.check || options.report.is_some();
    match (help, import) {
        (true, _) => Ok(Command::Help),
        (false, true) => Ok(Command::Import(options)),
        (false, false) if import_only => {
            Err("--saves, --check and --report go with --import".into())
        }
        (false, false) => Ok(Command::Window),
    }
}

/// What an import came to.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Outcome {
    /// The import's report, and what the build and the write did, as text.
    pub text: String,
    /// Whether the import succeeded: the save was checked, and written
    /// unless only a check was asked for.
    pub succeeded: bool,
    /// The new save's id and the folder it is in, when it was written.
    pub written: Option<(String, PathBuf)>,
}

impl Outcome {
    fn stopped(text: String) -> Outcome {
        Outcome {
            text,
            ..Outcome::default()
        }
    }
}

/// The editor that imports, as `meta.json` names it.
pub fn editor() -> Editor {
    Editor {
        build: Some(env!("KJK_GIT_SHA").into()),
        version: crate::VERSION.into(),
    }
}

/// kjk's `logs` folder, where an import's full report is kept.
pub fn logs() -> Option<PathBuf> {
    store::kjk_folder(|name| std::env::var(name).ok()).map(|folder| folder.join("logs"))
}

/// A save read and translated with kjk's install of its game: what a
/// check leaves for the build.
pub struct Translated {
    pub vanilla: VanillaSave,
    pub game: Game,
    pub install: Arc<Install>,
    pub translation: Translation,
}

/// What reading and translating a save came to.
pub enum Checked {
    /// The save could not be read: the reader's reason.
    Unread(String),
    /// The save's files do not agree on its game, so it was not translated.
    /// The report has the refusal.
    Refused(Report),
    /// kjk's install of the save's game could not be opened: why.
    NoInstall { game: Game, why: String },
    /// The save translated. Its report says whether the import is refused.
    Translated(Box<Translated>),
}

/// The save at `path` read and translated with kjk's install of its game,
/// which `install` opens.
pub fn check(path: &Path, install: impl FnOnce(Game) -> Result<Arc<Install>, String>) -> Checked {
    let vanilla = match fmt_odyssey::save::read_path(path) {
        Ok(vanilla) => vanilla,
        Err(error) => return Checked::Unread(error.to_string()),
    };
    let game = match save_import::game_of(&vanilla) {
        Ok(game) => game,
        Err(refusal) => {
            return Checked::Refused(Report {
                save: vanilla.folder.clone(),
                refusal: Some(refusal),
                ..Report::default()
            });
        }
    };
    let install = match install(game) {
        Ok(install) => install,
        Err(why) => return Checked::NoInstall { game, why },
    };
    let translation = save_import::translate(&vanilla, &install);
    Checked::Translated(Box::new(Translated {
        vanilla,
        game,
        install,
        translation,
    }))
}

/// The kjk save `translated` makes: its module planned with the installs
/// `discovery` finds, restored and checked. Nothing is written.
pub fn build(translated: &Translated, discovery: &vfs::Discovery) -> Result<Built, Failure> {
    let Translated {
        vanilla,
        game,
        install,
        translation,
    } = translated;
    let portraits = edit::InstallSource::open(discovery, *game)
        .ok()
        .and_then(|source| session::portraits::Portraits::read(&source));
    build::plan(discovery, *game, &translation.story).and_then(|level| {
        build::build(
            vanilla,
            translation,
            install,
            &level,
            portraits.as_ref(),
            &editor(),
        )
    })
}

/// The import `options` asks for, with the installs `discovery` finds,
/// its report kept in `logs`.
pub fn run(options: &Options, discovery: &vfs::Discovery, logs: Option<&Path>) -> Outcome {
    let open = |game| Install::open(discovery, game).map(Arc::new);
    let translated = match check(&options.save, open) {
        Checked::Unread(error) => {
            return Outcome::stopped(format!(
                "The save at {} could not be read. {error}\n",
                options.save.display()
            ));
        }
        Checked::Refused(report) => return Outcome::stopped(report.to_string()),
        Checked::NoInstall { game, why } => {
            return Outcome::stopped(format!(
                "kjk's install of {} could not be opened, so the save cannot be imported. {why}\n",
                save_import::report::game_name(game.key())
            ));
        }
        Checked::Translated(translated) => translated,
    };
    let mut text = translated.translation.report.to_string();
    if translated.translation.report.refusal.is_some() {
        return Outcome::stopped(text);
    }
    text.push('\n');
    let built = match build(&translated, discovery) {
        Ok(built) => built,
        Err(failure) => {
            text.push_str(&format!("{failure}\n"));
            return Outcome::stopped(text);
        }
    };
    text.push_str(&built.text());
    if options.check {
        text.push_str("Only a check was asked for, so nothing was written.\n");
        return Outcome {
            text,
            succeeded: true,
            written: None,
        };
    }
    let Some(root) = options.saves.clone().or_else(super::locate::default_saves) else {
        text.push_str("kjk's saves folder could not be found, so nothing was written. Name one with --saves.\n");
        return Outcome::stopped(text);
    };
    match build::write(&built, &root, logs, &text) {
        Ok(id) => {
            text.push_str(&format!(
                "The save was written as \"{}\", save {id} in {}.\n",
                built.meta.name,
                root.display()
            ));
            Outcome {
                text,
                succeeded: true,
                written: Some((id, root)),
            }
        }
        Err(why) => {
            text.push_str(&format!("The save could not be written. {why}\n"));
            Outcome::stopped(text)
        }
    }
}
