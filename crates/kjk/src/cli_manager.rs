//! The player's mod commands of `kjk mod` and `kjk profile` (plan section
//! 9.2). Each command goes through the mod service (`mod_manager`), so the
//! launcher, the command line and an AI use one set of rules.
//!
//! Every command takes `--json`. A change also takes `--actor`,
//! `--expect-rev` and `--dry-run`. The exit code is 0 when the command
//! worked and 2 when it was refused. A refused command names a stable
//! `error_code`, such as `REV_CONFLICT`.
//!
//! A command counts as an AI's unless its actor is "You", "kjk Studio" or
//! "Steam Workshop" (plan section 5.5). The default actor, "Command line",
//! is an AI's too, so a person passes `--actor You`.

use std::io::{BufRead, IsTerminal as _};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::{Arc, Mutex};

use mod_manager::bus::{mode_name, unnamed};
use mod_manager::checker::SharedChecks;
use mod_manager::issues::{self, DigestCache, Health, Issue};
use mod_manager::patch::{self, PatchView};
use mod_manager::projects::{self, Project};
use mod_manager::query::{issue_line, issues_text};
use mod_manager::scan::Checks;
use mod_manager::serve::{self, Out};
use mod_manager::setup::Setup;
use mod_manager::store::State;
use mod_manager::{
    Caller, Error, ErrorCode, ModCommand, Paths, Reply, Request, Service, Target, access,
    ai_error_json, error_json, explain, folders, mcp, ok_json, own, pending, query, text,
    untrusted,
};
use serde::Serialize;
use serde_json::{Value, json};
use vfs::check_time::CheckTime;

use crate::cli_mod::OutputFormat;
use crate::mod_find::{self, FindAnswer, FindWish};
use crate::mod_guide;
use crate::mod_making::{self, InitAnswer, NewWish, Who};
use crate::mod_preview::{self, PreviewAnswer, PreviewWish};
use crate::mod_reports;
use crate::mod_tools::Tools;
use crate::mod_try::{self, TryAnswer, TryWish};

/// The flags that every manager command takes.
#[derive(clap::Args, Clone, Debug, Default)]
pub struct Flags {
    /// Print one JSON object.
    #[arg(long)]
    json: bool,
    /// The game whose active profile the command uses: k1 or tsl. The global
    /// --profile flag names a profile by its slug instead.
    #[arg(long)]
    game: Option<String>,
    /// Who makes the change, as the history shows it. The default is the
    /// KJK_ACTOR variable, or "Command line". In an AI coding tool it is
    /// "An AI".
    #[arg(long)]
    actor: Option<String>,
    /// Refuse the change with REV_CONFLICT unless the newest revision is
    /// this one.
    #[arg(long)]
    expect_rev: Option<u64>,
    /// Show what would change, and change nothing.
    #[arg(long)]
    dry_run: bool,
}

/// The player's commands of `kjk mod`.
#[derive(clap::Subcommand)]
pub enum ManageCommand {
    /// Show the games, their active profiles, their health and the newest
    /// revision.
    Status {
        #[command(flatten)]
        flags: Flags,
    },
    /// List the mods of a profile in load order. A mod lower in the list wins
    /// over the mods above it.
    List {
        #[command(flatten)]
        flags: Flags,
    },
    /// Inspect an archive or a folder before adding it. kjk never runs a
    /// program from a mod.
    Inspect {
        /// A .zip, .7z or .kjkmod file, or a folder.
        path: PathBuf,
        #[command(flatten)]
        flags: Flags,
    },
    /// Add an archive, a folder or a library entry to the library and the
    /// profile. A mod with the same ID is updated in place.
    Add {
        /// A .zip, .7z or .kjkmod file, a folder, or a library entry such as
        /// tslrcm@1.8.6.
        path: PathBuf,
        /// The install option of a TSLPatcher mod.
        #[arg(long)]
        option: Option<String>,
        /// Add the mod turned off.
        #[arg(long)]
        off: bool,
        /// Put the mod at the end of the list. This is also the suggested
        /// place until kjk can sort mods.
        #[arg(long, value_parser = ["suggested", "end"], default_value = "suggested")]
        at: String,
        #[command(flatten)]
        flags: Flags,
    },
    /// Turn a mod on.
    Enable {
        name: String,
        #[command(flatten)]
        flags: Flags,
    },
    /// Turn a mod off. Its files stay in the library.
    Disable {
        name: String,
        #[command(flatten)]
        flags: Flags,
    },
    /// Move a mod: `move a after b`, `move a before b`, `move a top` or
    /// `move a bottom`.
    Move {
        name: String,
        #[arg(value_parser = ["before", "after", "top", "bottom"])]
        place: String,
        /// The mod to move before or after.
        other: Option<String>,
        #[command(flatten)]
        flags: Flags,
    },
    /// Set an option of a mod. `option <mod> namespace <name>` picks the
    /// install option of a TSLPatcher mod.
    #[command(name = "option")]
    SetOption {
        name: String,
        key: String,
        value: String,
        #[command(flatten)]
        flags: Flags,
    },
    /// Remove a mod from the profile. Its files stay in the library.
    Remove {
        name: String,
        #[command(flatten)]
        flags: Flags,
    },
    /// Pin a mod's place, so that sorting keeps it.
    Pin {
        name: String,
        #[command(flatten)]
        flags: Flags,
    },
    /// Release a pinned mod.
    Unpin {
        name: String,
        #[command(flatten)]
        flags: Flags,
    },
    /// Make this mod's copy of a file win, by hiding the copies of the mods
    /// after it.
    Prefer {
        name: String,
        file: String,
        #[command(flatten)]
        flags: Flags,
    },
    /// Keep the order of two mods: `keep b after a` or `keep a before b`.
    /// kjk saves an order rule, so that sorting never swaps the two mods. It
    /// also hides the warnings that the later mod replaces files of the
    /// earlier mod. The warnings come back when either mod changes.
    Keep {
        name: String,
        #[arg(value_parser = ["before", "after"])]
        place: String,
        /// The other mod.
        other: String,
        #[command(flatten)]
        flags: Flags,
    },
    /// Show the fields that two mods set to different values in their
    /// .rec.toml files (the issue M201). With --take, make a small mod in My
    /// mods with the values that you choose, and load it after both mods.
    Patch {
        /// The name or the ID of a mod in the profile.
        first: String,
        /// The name or the ID of the other mod.
        second: String,
        /// Take the value of a mod for a field: `--take <field>=<mod>`. The
        /// name of a record chooses all of its fields. Repeat it for more
        /// fields. A later patch of the same two mods keeps the earlier
        /// choices.
        #[arg(long, value_name = "FIELD=MOD")]
        take: Vec<String>,
        /// Make the patch again, with the same choices and the values that the
        /// two mods have now. The profile must have a patch for the two mods.
        #[arg(long)]
        again: bool,
        #[command(flatten)]
        flags: Flags,
    },
    /// Ignore a warning code (M2xx) for one or more mods until any of them
    /// changes.
    Ignore {
        code: String,
        #[arg(required = true)]
        mods: Vec<String>,
        #[command(flatten)]
        flags: Flags,
    },
    /// Stop ignoring a warning code (M2xx) for one or more mods.
    Unignore {
        code: String,
        #[arg(required = true)]
        mods: Vec<String>,
        #[command(flatten)]
        flags: Flags,
    },
    /// Make, rename, remove or fill a group of mods: `group new <name>`,
    /// `group rename <name> <new name>`, `group remove <name>` or `group add
    /// <name> <mod>...`. Groups sort the launcher's list and never change
    /// what the game loads.
    Group {
        #[arg(value_parser = ["new", "rename", "remove", "add"])]
        verb: String,
        /// The group, then the new name for rename, or the mods for add.
        #[arg(required = true)]
        words: Vec<String>,
        #[command(flatten)]
        flags: Flags,
    },
    /// Take mods out of their groups.
    Ungroup {
        #[arg(required = true)]
        mods: Vec<String>,
        #[command(flatten)]
        flags: Flags,
    },
    /// Switch a part of the game on or off: ja, override or workshop. While
    /// Jedi Academy is off, the mods that need it wait and the game plays in
    /// Classic combat.
    Foundation {
        #[arg(value_parser = ["ja", "override", "workshop"])]
        part: String,
        #[arg(value_parser = ["on", "off"])]
        state: String,
        #[command(flatten)]
        flags: Flags,
    },
    /// Choose the combat mode of the profile: ja, advanced, classic or the ID
    /// of a mod that adds a mode. With `settings`, the profile has no mode of
    /// its own, and the game plays the mode of its settings.
    CombatMode {
        mode: String,
        #[command(flatten)]
        flags: Flags,
    },
    /// Turn one Steam Workshop item on or off, or move it in the load order:
    /// `workshop off <item>`, or `workshop move <item> --before <item>`. An
    /// item that loads later wins.
    Workshop {
        #[arg(value_parser = ["on", "off", "move"])]
        verb: String,
        /// The ID of the item, which `kjk mod list` shows.
        item: String,
        /// Load the item before this one.
        #[arg(long, value_name = "ITEM")]
        before: Option<String>,
        /// Load the item after this one.
        #[arg(long, value_name = "ITEM")]
        after: Option<String>,
        #[command(flatten)]
        flags: Flags,
    },
    /// List the library with each mod's size and the profiles that use it.
    /// `library delete <entry>` deletes a mod's files, and only a person may
    /// run it.
    Library {
        /// `delete` and a library entry, or nothing to list the library.
        words: Vec<String>,
        /// List only the mods that no profile uses.
        #[arg(long)]
        unused: bool,
        #[command(flatten)]
        flags: Flags,
    },
    /// List the mods in My mods, which are the mods that the player and their
    /// AI make, with their folders and the profiles that use them.
    MyMods {
        #[command(flatten)]
        flags: Flags,
    },
    /// List the profile's issues. Without --quick, kjk also opens the game
    /// install, applies the TSLPatcher mods and compares the mods' files.
    Issues {
        /// Check only the profile and the mods' manifests.
        #[arg(long)]
        quick: bool,
        #[command(flatten)]
        flags: Flags,
    },
    /// Search the names of the files in the mods of a profile. Case does not
    /// matter.
    Files {
        query: String,
        #[command(flatten)]
        flags: Flags,
    },
    /// List the newest changes, newest first.
    History {
        #[arg(long, default_value_t = 20)]
        count: usize,
        #[command(flatten)]
        flags: Flags,
    },
    /// Undo the newest change.
    Undo {
        #[command(flatten)]
        flags: Flags,
    },
    /// Redo the change that was undone last.
    Redo {
        #[command(flatten)]
        flags: Flags,
    },
    /// Restore every profile to its state at a revision.
    Restore {
        rev: u64,
        #[command(flatten)]
        flags: Flags,
    },
    /// Apply text commands from a file, or from standard input, as one
    /// revision. Each line is one command, such as `move k1cp after k1r`.
    /// Lines that start with # are skipped, and so are `begin` and `end`.
    /// kjk applies all of the commands or none of them.
    Batch {
        #[arg(long)]
        file: Option<PathBuf>,
        #[command(flatten)]
        flags: Flags,
    },
    /// Show what text commands would change, the health after them and the
    /// issues that they add or solve, and write nothing. Each argument is one
    /// command, such as "move k1cp after k1r". Without arguments, the
    /// commands come from --file or from standard input.
    Plan {
        lines: Vec<String>,
        #[arg(long)]
        file: Option<PathBuf>,
        #[command(flatten)]
        flags: Flags,
    },
    /// Show what kjk can prove about one issue: the mods and their places in
    /// the load order, each copy of the file, and the rows and fields that a
    /// TSLPatcher mod changes.
    Explain {
        /// The issue's code, such as M202.
        code: String,
        /// The mods that the issue names.
        mods: Vec<String>,
        /// One file of the issue. Without it, the answer covers each file
        /// of the issue.
        #[arg(long)]
        file: Option<String>,
        #[command(flatten)]
        flags: Flags,
    },
    /// List the plans that wait for the player's approval, or show one plan
    /// and its status: waiting, approved, rejected, stale or expired.
    Pending {
        plan_id: Option<String>,
        #[command(flatten)]
        flags: Flags,
    },
    /// Approve a waiting plan, which applies its change. Only the player may
    /// run it, with --actor You.
    Approve {
        plan_id: String,
        #[command(flatten)]
        flags: Flags,
    },
    /// Reject a waiting plan. Only the player may run it, with --actor You.
    Reject {
        plan_id: String,
        #[command(flatten)]
        flags: Flags,
    },
    /// Show the AI access mode, or change it: allow, ask or off. `pause`
    /// pauses AI changes, and `resume` ends the pause. Only the player may
    /// change the mode or resume, with --actor You. While the mode is off or
    /// AI is paused, an AI only reads and checks mods.
    Access {
        #[arg(value_parser = ["allow", "ask", "off", "pause", "resume"])]
        change: Option<String>,
        #[command(flatten)]
        flags: Flags,
    },
    /// Show the mods folders, or change them. --library moves the library to
    /// a new folder, and --keep-downloads on keeps a copy of each added
    /// archive in <kjk>/mods/downloads. Only the player may change them, with
    /// --actor You.
    Folders {
        #[arg(long)]
        library: Option<PathBuf>,
        /// Move the library although kjk does not find the files of the old
        /// one, such as when its disk is broken. The mods from it are paused
        /// until you add them again.
        #[arg(long, requires = "library")]
        without_old_files: bool,
        #[arg(long, value_parser = ["on", "off"])]
        keep_downloads: Option<String>,
        #[command(flatten)]
        flags: Flags,
    },
    /// Speak the Model Context Protocol on standard input and output, for an
    /// AI. Every call counts as the AI's, and its changes name the AI's
    /// client as their actor.
    Mcp,
    /// Speak the JSON lines protocol on standard input and output, for the
    /// launcher.
    Serve {
        #[command(flatten)]
        flags: Flags,
    },
    /// Print a line for every change from any program, until stopped.
    Watch {
        #[command(flatten)]
        flags: Flags,
    },
    /// Print a Markdown report of the profile and its issues.
    Report {
        #[command(flatten)]
        flags: Flags,
    },
}

/// The profile commands of `kjk profile` that go through the mod service.
#[derive(clap::Subcommand)]
pub enum ProfileManage {
    /// List the profiles.
    List {
        #[command(flatten)]
        flags: Flags,
    },
    /// Make a profile that loads the game without mods, or a copy of --from.
    New {
        name: String,
        #[arg(long)]
        from: Option<String>,
        #[command(flatten)]
        flags: Flags,
    },
    /// Copy a profile under a new name.
    Copy {
        from: String,
        name: String,
        #[command(flatten)]
        flags: Flags,
    },
    /// Make a profile the active profile of its game.
    Use {
        slug: String,
        #[command(flatten)]
        flags: Flags,
    },
    /// Change a profile's name. Its slug stays the same.
    Rename {
        slug: String,
        name: String,
        #[command(flatten)]
        flags: Flags,
    },
    /// Delete a profile. `kjk mod undo` brings it back.
    Delete {
        slug: String,
        #[command(flatten)]
        flags: Flags,
    },
    /// Lock the profile for a playthrough. An AI then cannot change it.
    Lock {
        #[command(flatten)]
        flags: Flags,
    },
    /// Unlock the profile. Only a person may run it.
    Unlock {
        #[command(flatten)]
        flags: Flags,
    },
    /// Export a profile to a .kjkprofile file. The file lists the mods and
    /// contains none of their files.
    Export {
        path: PathBuf,
        #[command(flatten)]
        flags: Flags,
    },
    /// Import a .kjkprofile file as a new profile. kjk pauses the mods that
    /// the library does not have.
    Import {
        path: PathBuf,
        #[arg(long)]
        name: Option<String>,
        #[command(flatten)]
        flags: Flags,
    },
}

/// The kjk folder.
pub(crate) fn kjk_paths() -> mod_manager::Result<Paths> {
    kjk_game::profile::manager_paths().ok_or_else(|| {
        Error::new(
            ErrorCode::Io,
            "kjk cannot find its folder. Set KJK_HOME, or run kjk once.",
        )
    })
}

/// The service on the kjk folder, with the Default profiles made and the
/// mods folder's README written.
fn service() -> mod_manager::Result<Service> {
    let paths = kjk_paths()?;
    mod_manager::store::ensure_defaults(&paths, &[vfs::Game::Kotor1, vfs::Game::Kotor2])?;
    mod_manager::readme::write(&paths);
    let mut service = Service::new(paths);
    service.in_ai_tool = in_ai_tool();
    Ok(service)
}

/// The profile that the global --profile flag and --game name. --profile
/// takes a slug, or the path of a profile in the profiles folder.
fn target(flags: &Flags, profile: Option<&Path>) -> mod_manager::Result<Target> {
    let profile = match profile {
        None => None,
        Some(path) => {
            let in_profiles = kjk_game::profile::manager_paths()
                .is_some_and(|paths| path.parent() == Some(paths.profiles().as_path()));
            let stem = path
                .file_stem()
                .map(|stem| stem.to_string_lossy().into_owned())
                .filter(|_| in_profiles);
            match mod_manager::slug::named_by(path).or(stem) {
                Some(slug) => Some(slug),
                None => {
                    return Err(Error::bad(own!(
                        "the mod manager changes only the profiles in kjk's profiles folder, and {} is elsewhere",
                        path.display()
                    ))
                    .hint("pass the profile's slug, such as --profile default-tsl"));
                }
            }
        }
    };
    Ok(Target {
        profile,
        game: flags.game.clone(),
    })
}

/// The actor of a command: --actor, else the KJK_ACTOR variable, else
/// "Command line", or "An AI" in an AI coding tool.
fn actor(flags: &Flags) -> String {
    actor_named(flags.actor.clone())
}

fn actor_named(named: Option<String>) -> String {
    let named = named.or_else(|| {
        std::env::var("KJK_ACTOR")
            .ok()
            .filter(|actor| !actor.is_empty())
    });
    untrusted::clean(&named.unwrap_or_else(|| unnamed(in_ai_tool()).to_string()))
}

/// Who runs a command with the flag `--actor` set to `actor`.
fn who(actor: Option<String>) -> Who {
    let actor = actor_named(actor);
    Who {
        caller: caller_of(&actor),
        actor,
        session: None,
    }
}

/// `kjk mod guide`.
pub(crate) fn guide(topic: Option<&str>, section: Option<&str>, json: bool) -> ExitCode {
    let flags = Flags {
        json,
        ..Flags::default()
    };
    let answer = mod_guide::guide(topic, section);
    let for_ai = ForAi {
        json: untrusted::json,
        kept: mod_guide::KEPT,
        quotes: false,
    };
    finish_for(&flags, answer, |guide| guide.text.clone(), &for_ai)
}

/// `kjk mod find`.
pub(crate) fn find(wish: &FindWish, actor: Option<String>, json: bool) -> ExitCode {
    let flags = Flags {
        json,
        actor,
        ..Flags::default()
    };
    let answer = service().and_then(|service| mod_find::find(&service, wish));
    let for_ai = ForAi {
        json: FindAnswer::for_ai,
        kept: mod_find::KEPT,
        quotes: true,
    };
    finish_for(&flags, answer, FindAnswer::said, &for_ai)
}

/// `kjk mod new`.
pub(crate) fn new_mod(
    mut wish: NewWish,
    actor: Option<String>,
    json: bool,
    profile: Option<&Path>,
) -> ExitCode {
    let flags = Flags {
        json,
        actor: actor.clone(),
        ..Flags::default()
    };
    let answer = target(&flags, profile).and_then(|target| {
        wish.profile = target.profile;
        mod_making::new_mod(&service()?, &wish, &who(actor))
    });
    finish(&flags, answer, |answer| {
        let added = answer.added.as_ref().map(reply_text);
        let hint = answer.hint.clone();
        [Some(answer.made.said()), added, answer.note.clone(), hint]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join("\n")
    })
}

/// `kjk mod init`.
pub(crate) fn init_mod(dir: &Path, git: bool, actor: Option<String>, json: bool) -> ExitCode {
    let flags = Flags {
        json,
        actor: actor.clone(),
        ..Flags::default()
    };
    let answer =
        service().and_then(|service| mod_making::init_mod(&service, dir, git, &who(actor)));
    finish(&flags, answer, InitAnswer::said)
}

/// `kjk mod preview`.
pub(crate) fn preview(wish: &PreviewWish, actor: Option<String>, json: bool) -> ExitCode {
    let flags = Flags {
        json,
        actor: actor.clone(),
        ..Flags::default()
    };
    let who = who(actor);
    let answer =
        working(&who).and_then(|service| mod_preview::preview(&service, wish, &who, &mut || {}));
    let for_ai = ForAi {
        json: PreviewAnswer::for_ai,
        kept: &[],
        quotes: true,
    };
    finish_for(&flags, answer, PreviewAnswer::said, &for_ai)
}

/// `kjk mod try`.
pub(crate) fn try_mod(wish: &TryWish, actor: Option<String>, json: bool) -> ExitCode {
    let flags = Flags {
        json,
        actor: actor.clone(),
        ..Flags::default()
    };
    let who = who(actor);
    let answer =
        working(&who).and_then(|service| mod_try::try_mod(&service, wish, &who, &mut || {}));
    let code = answer.as_ref().ok().map(TryAnswer::code);
    let for_ai = ForAi {
        json: TryAnswer::for_ai,
        kept: mod_try::KEPT,
        quotes: true,
    };
    let printed = finish_for(&flags, answer, TryAnswer::said, &for_ai);
    code.unwrap_or(printed)
}

/// The folder of the mod `dir` for `kjk mod build`, and with `package` also
/// the file for `kjk mod pack`. An AI that names itself as the actor, as the
/// skill kjk-mods says, has the limits of the MCP tools. An AI coding tool
/// that names nobody has them too, for a mod in a folder of the mod manager.
/// Everybody else can name any folder.
pub(crate) fn work_paths(
    actor: Option<String>,
    dir: &Path,
    package: Option<Option<&Path>>,
) -> mod_manager::Result<(PathBuf, Option<PathBuf>)> {
    let who = who(actor);
    let service = working(&who)?;
    if !is_ai(&who, dir) {
        let file = package.flatten().map(Path::to_path_buf);
        return Ok((check_target(dir), file));
    }
    match package {
        None => Ok((mod_making::build_folder(&service, dir, &who)?, None)),
        Some(out) => {
            let dir = mod_making::mod_folder(&service, dir, &who)?;
            let file = mod_making::package_file(&service, &dir, out, &who)?;
            Ok((dir, Some(file)))
        }
    }
}

/// The service for a command that does more than read, such as `kjk mod try`.
/// An AI may not run such a command while AI access is off or paused, wherever
/// the mod is.
fn working(who: &Who) -> mod_manager::Result<Service> {
    let service = service()?;
    if who.counts_as_ai(in_ai_tool()) {
        access::Access::read(&service.paths)?.allows_ai_changes()?;
    }
    Ok(service)
}

/// Whether this command may write a file. The commands without an `--actor`,
/// such as `kjk mod sign`, ask this before they start ([`working`]).
pub(crate) fn may_write() -> mod_manager::Result<()> {
    working(&who(None)).map(drop)
}

/// Whether an AI works on the mod `dir` ([`Who::is_ai`]).
fn is_ai(who: &Who, dir: &Path) -> bool {
    let managed = kjk_paths().is_ok_and(|paths| paths.is_managed(&check_target(dir)));
    who.is_ai(in_ai_tool(), managed)
}

/// The report `text` of a command about a mod for the one who asked
/// ([`mod_reports::printed`]). `quoting` names the parts that quote the mod.
pub(crate) fn report(
    actor: Option<String>,
    (text, format): (&str, OutputFormat),
    quoting: &[&'static str],
) -> String {
    let ai = who(actor).reads_as_ai(in_ai_tool());
    let paths = kjk_paths().ok();
    mod_reports::printed(text, format, ai.then_some((quoting, paths.as_ref())))
}

/// Which mods' Rust code `kjk mod check` may build ([`Who::may_build`]).
pub(crate) fn may_build(paths: Option<&Paths>) -> impl Fn(&Path) -> bool {
    let (who, here) = (who(None), player_is_here());
    move |folder| who.may_build(here, paths.is_none_or(|paths| paths.is_own(folder)))
}

/// Prints why kjk refused a command of the actor `actor`, and answers the exit
/// code.
pub(crate) fn refused(json: bool, actor: Option<String>, error: Error) -> ExitCode {
    let flags = Flags {
        json,
        actor,
        ..Flags::default()
    };
    finish::<Value>(&flags, Err(error), |_| String::new())
}

/// Whether an AI coding tool runs this command
/// ([`access::AI_TOOL_VARS`]).
fn in_ai_tool() -> bool {
    access::in_ai_tool(|name| std::env::var(name).ok())
}

/// The time of a `kjk mod check` that this command runs.
pub(crate) fn check_time() -> CheckTime {
    crate::mod_time::check_time(who(None).reads_as_ai(in_ai_tool()))
}

/// Whether the player types this command in a terminal
/// ([`access::player_is_here`]).
fn player_is_here() -> bool {
    let terminals = std::io::stdin().is_terminal() && std::io::stdout().is_terminal();
    access::player_is_here(terminals, |name| std::env::var(name).ok())
}

/// Who sends a command with the actor `actor`: the player when the actor
/// is "You", kjk Studio or the Steam Workshop by their names, and an AI
/// otherwise. kjk treats "You" as the player only partly when an AI coding
/// tool runs the command, or when nobody types it in a terminal
/// ([`Caller::PersonInAiTool`]).
fn caller_of(actor: &str) -> Caller {
    Caller::of_actor_in(actor, player_is_here())
}

/// Who sends a command with the flags `flags`.
fn caller(flags: &Flags) -> Caller {
    caller_of(&actor(flags))
}

/// The profiles that use a mod, as text.
fn used_by(profiles: &[String]) -> String {
    match profiles {
        [] => "not in a profile".to_string(),
        profiles => format!("used by {}", profiles.join(", ")),
    }
}

/// The name of the game with the key `key`, or of both games for a mod for
/// KOTOR and KOTOR II alike.
fn game_named(key: &'static str) -> &'static str {
    if key == record::BOTH_GAMES {
        return issues::BOTH_GAMES_NAME;
    }
    vfs::Game::from_key(key).map_or(key, issues::game_name)
}

/// `count` and `noun`, with the noun in the plural unless the count is 1.
fn counted(count: usize, noun: &str) -> String {
    if count == 1 {
        format!("1 {noun}")
    } else {
        format!("{count} {noun}s")
    }
}

/// What an AI gets of an answer of the type `T`.
struct ForAi<T> {
    /// The JSON of the answer.
    json: fn(&T) -> Value,
    /// The fields with text that no mod wrote ([`untrusted::for_ai`]).
    kept: &'static [&'static str],
    /// Whether the text of the answer can quote a mod.
    quotes: bool,
}

/// Prints the answer and answers the exit code.
fn finish<T: Serialize>(
    flags: &Flags,
    answer: mod_manager::Result<T>,
    text: impl FnOnce(&T) -> String,
) -> ExitCode {
    let for_ai = ForAi {
        json: untrusted::json,
        kept: &[],
        quotes: true,
    };
    finish_for(flags, answer, text, &for_ai)
}

/// Prints the answer as [`finish`] does. An AI gets the JSON that `for_ai`
/// makes, with the text of mods only in `untrusted_metadata`. Text for a
/// terminal can name a mod or a file of a mod, so each line of it is cleaned.
fn finish_for<T: Serialize>(
    flags: &Flags,
    answer: mod_manager::Result<T>,
    text: impl FnOnce(&T) -> String,
    for_ai: &ForAi<T>,
) -> ExitCode {
    let ai = who(flags.actor.clone()).reads_as_ai(in_ai_tool());
    match answer {
        Ok(answer) => {
            let text = || untrusted::clean_lines(&text(&answer));
            let said = match (flags.json, ai) {
                (true, true) => {
                    let paths = kjk_paths().ok();
                    let json = ok_json((for_ai.json)(&answer));
                    untrusted::for_ai(json, paths.as_ref(), for_ai.kept).to_string()
                }
                (true, false) => ok_json(untrusted::json(&answer)).to_string(),
                (false, true) if for_ai.quotes => untrusted::noted(&text()),
                (false, _) => text(),
            };
            outln!("{said}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            if flags.json {
                let json = if ai { ai_error_json } else { error_json };
                outln!("{}", json(&error));
            } else {
                let hint = (error.hint.iter()).map(|hint| format!("\nTry: {hint}"));
                let text = format!("{error}{}", hint.collect::<String>());
                let text = untrusted::clean_lines(&text);
                let text = if ai { untrusted::noted(&text) } else { text };
                eprintln!("{text}");
            }
            ExitCode::from(2)
        }
    }
}

/// Applies `commands` as one request.
fn apply(flags: &Flags, profile: Option<&Path>, commands: Vec<ModCommand>) -> ExitCode {
    let answer = (|| {
        let service = service()?;
        let actor = actor(flags);
        let request = Request {
            commands,
            target: target(flags, profile)?,
            caller: caller_of(&actor),
            actor: Some(actor),
            expect_rev: flags.expect_rev,
            dry_run: flags.dry_run,
            // The service finds the actor's command-line session.
            session: None,
        };
        service.apply(&request, &mut |_| {})
    })();
    finish(flags, answer, reply_text)
}

/// `text`, and a line that asks the player to run the full check when the
/// last one of the active profile of `game` is old or missing.
fn with_check_note(text: String, health: &Health, game: &str) -> String {
    match health.check_note() {
        Some(note) => {
            format!("{text}\n{note} Run kjk mod issues --game {game} to check them now.")
        }
        None => text,
    }
}

/// The Game setup of a profile as text.
fn setup_lines(setup: &Setup) -> Vec<String> {
    let on_off = |on: bool| if on { "on" } else { "off" };
    let ja = &setup.jedi_academy;
    let mut lines = vec![format!(
        "Jedi Academy: {}{}",
        match ja.state {
            "missing" => "kjk cannot find it",
            state => state,
        },
        match ja.mods.as_slice() {
            [] => String::new(),
            mods => format!(". These mods need it: {}", mods.join(", ")),
        }
    )];
    if let Some(mode) = &setup.game.combat_mode {
        lines.push(format!(
            "Combat mode: {}",
            untrusted::clean(mode_name(mode))
        ));
    }
    lines.push(format!(
        "Override folder: {}, {}",
        on_off(setup.override_folder.on),
        counted(setup.override_folder.files, "file")
    ));
    if setup.workshop.supported {
        lines.push(format!(
            "Steam Workshop: {}, {}",
            on_off(setup.workshop.on),
            counted(setup.workshop.items.len(), "item")
        ));
        lines.extend(setup.workshop.items.iter().map(|item| {
            let title = item
                .title
                .map_or_else(String::new, |title| format!(", {title}"));
            format!(
                "{:>5}. [{}] {}{title}",
                item.place,
                on_off(item.on),
                item.id
            )
        }));
    }
    lines
}

fn reply_text(reply: &Reply) -> String {
    let mut lines = Vec::new();
    if let Some(waiting) = &reply.pending {
        lines.push(waiting.message.to_string());
        lines.push(format!(
            "The plan is {}. kjk mod pending {} shows what the player decided.",
            waiting.plan_id, waiting.plan_id
        ));
        if !waiting.launcher_open {
            lines.push("The launcher is closed, so ask the player to open it.".to_string());
        }
        return lines.join("\n");
    }
    match (reply.changed, reply.dry_run) {
        (false, _) => lines.push(format!(
            "Nothing changed. The newest revision is {}.",
            reply.rev
        )),
        (true, true) => lines.push("This would change the mods. Nothing was written.".to_string()),
        (true, false) if !reply.restored.is_empty() => lines.push(format!(
            "The files of {} are back in the library.",
            reply.restored.join(", ")
        )),
        (true, false) => lines.push(format!("Saved as revision {}.", reply.rev)),
    }
    if let (Some(profile), Some(health)) = (&reply.profile, &reply.health) {
        lines.push(format!("{profile}: {}", health.line));
    }
    lines.extend(
        reply
            .issues_added
            .iter()
            .map(|issue| format!("New issue: {}", issue_line(issue))),
    );
    lines.extend(
        reply
            .issues_solved
            .iter()
            .map(|issue| format!("Solved: {}", issue_line(issue))),
    );
    for (what, mods) in [
        ("This pauses", &reply.pauses),
        ("This brings back", &reply.resumes),
    ] {
        if !mods.is_empty() {
            lines.push(format!("{what} {}.", mods.join(", ")));
        }
    }
    if reply.applies_on_next_start {
        lines.push("kjk is running. The change applies when kjk starts next.".to_string());
    }
    lines.join("\n")
}

/// The plans as text, one line each.
fn plans_text(plans: &[pending::View]) -> String {
    if plans.is_empty() {
        return "No plans.".to_string();
    }
    plans
        .iter()
        .map(|plan| {
            let summary = plan.untrusted_metadata["summary"].as_str().unwrap_or("");
            format!(
                "{}  {}  by {} at revision {}: {summary}",
                plan.plan_id,
                plan.status.as_str(),
                plan.actor,
                plan.expect_rev
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The full issue check with the game install, which only this program
/// can run.
struct GameChecks;

impl Checks for GameChecks {
    fn install_issues(
        &self,
        paths: &Paths,
        _: &str,
        profile: &vfs::profile::Profile,
    ) -> mod_manager::Result<Vec<Issue>> {
        let found = deep_issues(paths, profile);
        kjk_game::installs::close_all();
        found
    }
}

pub(crate) fn run(cmd: ManageCommand, profile: Option<&Path>) -> ExitCode {
    use ManageCommand as C;
    let one = |flags: &Flags, command: ModCommand| apply(flags, profile, vec![command]);
    // A command made by one of the text parser's helpers, which the
    // commands of `kjk mod batch` and of the MCP server use too.
    let built = |flags: &Flags, command: mod_manager::Result<ModCommand>| match command {
        Ok(command) => one(flags, command),
        Err(error) => finish::<Reply>(flags, Err(error), |_| String::new()),
    };
    match cmd {
        C::Status { flags } => finish(
            &flags,
            service().and_then(|s| query::status(&s.paths)),
            |status| {
                let mut lines: Vec<String> = status
                    .games
                    .iter()
                    .map(|game| match (&game.active, &game.name, &game.health) {
                        (Some(slug), Some(name), Some(health)) => {
                            let game_name = game_named(game.game);
                            let line = format!("{game_name}: {name} ({slug}). {}", health.line);
                            with_check_note(line, health, game.game)
                        }
                        _ => format!("{}: no active profile", game_named(game.game)),
                    })
                    .collect();
                lines.push(format!("The newest revision is {}.", status.rev));
                if status.running {
                    lines.push("kjk is running.".to_string());
                }
                lines.join("\n")
            },
        ),
        C::List { flags } => {
            let answer = service().and_then(|s| query::list(&s, &target(&flags, profile)?));
            finish(&flags, answer, |listing| {
                let mut lines = vec![format!(
                    "{} ({}), {}, revision {}. {}{}",
                    listing.name,
                    listing.profile,
                    game_named(listing.game),
                    listing.rev,
                    listing.health.line,
                    if listing.locked {
                        ". Locked for a playthrough."
                    } else {
                        ""
                    }
                )];
                lines.extend(setup_lines(&listing.setup));
                for (n, row) in listing.mods.iter().enumerate() {
                    let mut line = format!(
                        "{:>3}. {} {} ({})",
                        n + 1,
                        if row.enabled { "[on] " } else { "[off]" },
                        row.name,
                        row.kind
                    );
                    if let Some(title) = row.title.as_ref().filter(|title| **title != row.name) {
                        line.push_str(&format!(", {}", untrusted::clean(title)));
                    }
                    if let Some(option) = &row.option {
                        line.push_str(&format!(", option {}", untrusted::clean(option)));
                    }
                    if row.pinned {
                        line.push_str(", pinned");
                    }
                    if !row.hidden_files.is_empty() {
                        line.push_str(&format!(
                            ", {} hidden",
                            counted(row.hidden_files.len(), "file")
                        ));
                    }
                    if let Some(code) = row.paused {
                        line.push_str(&format!(", paused by {code}"));
                    }
                    if let Some(group) =
                        (listing.groups.iter()).find(|group| group.mods.contains(&row.name))
                    {
                        line.push_str(&format!(", in the group {}", group.name));
                    }
                    lines.push(line);
                }
                with_check_note(lines.join("\n"), &listing.health, listing.game)
            })
        }
        C::Inspect { path, flags } => {
            let path = std::path::absolute(&path).unwrap_or(path);
            let answer = service().and_then(|s| s.inspect(&path, caller(&flags), &mut |_| {}));
            finish(&flags, answer, |found| {
                let value = serde_json::to_value(found).unwrap_or(Value::Null);
                let mut lines = vec![format!("{} ({})", untrusted::clean(&found.name), found.id)];
                for key in ["kind", "game", "files", "bytes"] {
                    if let Some(field) = value.get(key).filter(|field| !field.is_null()) {
                        lines.push(format!(
                            "  {key}: {}",
                            field
                                .as_str()
                                .map_or_else(|| field.to_string(), str::to_string)
                        ));
                    }
                }
                if let Some(version) = &found.version {
                    lines.push(format!("  version: {}", untrusted::clean(version)));
                }
                for option in &found.options {
                    lines.push(format!("  option: {}", untrusted::clean(&option.name)));
                }
                lines.join("\n")
            })
        }
        C::Add {
            path,
            option,
            off,
            at,
            flags,
        } => {
            // A relative path is read from the current folder, and the
            // service sees it whole. A name that is no file, such as
            // `tslrcm@1.8.6`, names an entry of the library.
            let path = if path.exists() {
                std::path::absolute(&path).unwrap_or(path)
            } else {
                path
            };
            let command = text::at(Some(&at)).map(|at| ModCommand::Add {
                path,
                option,
                off,
                at,
            });
            built(&flags, command)
        }
        C::Enable { name, flags } => one(&flags, ModCommand::Enable { name }),
        C::Disable { name, flags } => one(&flags, ModCommand::Disable { name }),
        C::Move {
            name,
            place,
            other,
            flags,
        } => built(
            &flags,
            text::place(&place, other).map(|to| ModCommand::Move { name, to }),
        ),
        C::SetOption {
            name,
            key,
            value,
            flags,
        } => one(&flags, ModCommand::Option { name, key, value }),
        C::Remove { name, flags } => one(&flags, ModCommand::Remove { name }),
        C::Pin { name, flags } => one(&flags, ModCommand::Pin { name }),
        C::Unpin { name, flags } => one(&flags, ModCommand::Unpin { name }),
        C::Prefer { name, file, flags } => one(&flags, ModCommand::Prefer { name, file }),
        C::Keep {
            name,
            place,
            other,
            flags,
        } => built(&flags, text::keep(name, &place, other)),
        C::Patch {
            first,
            second,
            take,
            again,
            flags,
        } => {
            let mods = vec![first, second];
            if take.is_empty() && !again {
                let answer =
                    service().and_then(|s| patch::view(&s, &target(&flags, profile)?, &mods));
                return finish(&flags, answer, PatchView::text);
            }
            built(&flags, text::patch(mods, &take, again))
        }
        C::Ignore { code, mods, flags } => one(&flags, ModCommand::Ignore { code, mods }),
        C::Unignore { code, mods, flags } => one(&flags, ModCommand::Unignore { code, mods }),
        C::Group { verb, words, flags } => built(&flags, text::group(&verb, words)),
        C::Ungroup { mods, flags } => one(&flags, ModCommand::Ungroup { mods }),
        C::Foundation { part, state, flags } => {
            let command = text::part(&part).and_then(|part| {
                let on = text::on_off(&state)?;
                Ok(ModCommand::Foundation { part, on })
            });
            built(&flags, command)
        }
        C::CombatMode { mode, flags } => one(&flags, text::combat_mode(mode)),
        C::Workshop {
            verb,
            item,
            before,
            after,
            flags,
        } => {
            let command = match (verb.as_str(), &before, &after) {
                ("move", ..) => text::workshop_place(before, after)
                    .map(|to| ModCommand::WorkshopMove { item, to }),
                (_, None, None) => {
                    text::on_off(&verb).map(|on| ModCommand::WorkshopItem { item, on })
                }
                _ => Err(Error::bad(
                    "only workshop move takes --before <item> or --after <item>",
                )),
            };
            built(&flags, command)
        }
        C::MyMods { flags } => {
            let answer = service().map(|service| projects::my_mods(&service.paths));
            finish(&flags, answer, |mods| {
                if mods.is_empty() {
                    return "My mods is empty.".to_string();
                }
                let lines = mods.iter().map(|one| {
                    let game = one.game.map_or("broken mod.toml", game_named);
                    let used = used_by(&one.used_by);
                    format!("{}  {game}  {used}  {}", one.id, one.folder.display())
                });
                lines.collect::<Vec<_>>().join("\n")
            })
        }
        C::Library {
            words,
            unused,
            flags,
        } => match words.as_slice() {
            [] => finish(
                &flags,
                service().and_then(|s| query::library(&s.paths, unused)),
                |rows| {
                    if rows.is_empty() {
                        let nothing = match unused {
                            true => "The library has no unused mods.",
                            false => "The library is empty.",
                        };
                        return nothing.to_string();
                    }
                    rows.iter()
                        .map(|row| {
                            format!(
                                "{}  {}  {}  {}  {}",
                                row.entry.key(),
                                untrusted::clean(&row.entry.name),
                                row.entry.layer_kind,
                                text::size(row.entry.bytes),
                                used_by(&row.used_by)
                            )
                        })
                        .collect::<Vec<_>>()
                        .join("\n")
                },
            ),
            [verb, key] if verb == "delete" => {
                one(&flags, ModCommand::LibraryDelete { key: key.clone() })
            }
            _ => finish::<Reply>(
                &flags,
                Err(Error::bad("write library, or library delete <entry>")),
                |_| String::new(),
            ),
        },
        C::Issues { quick, flags } => {
            let checks: Option<&dyn Checks> = if quick { None } else { Some(&GameChecks) };
            let answer =
                service().and_then(|s| query::issues(&s, &target(&flags, profile)?, checks));
            finish(&flags, answer, |found| issues_text(found))
        }
        C::Files { query, flags } => {
            let answer =
                service().and_then(|s| query::files(&s, &target(&flags, profile)?, &query));
            finish(&flags, answer, query::files_text)
        }
        C::History { count, flags } => finish(
            &flags,
            service().and_then(|s| query::history_lines(&s.paths, count)),
            |lines| {
                if lines.is_empty() {
                    return "No changes yet.".to_string();
                }
                lines
                    .iter()
                    .map(|line| {
                        let summary = line.untrusted_metadata["summary"].as_str().unwrap_or("");
                        let approved = line
                            .plan
                            .as_deref()
                            .map(|plan| format!(" (approved plan {plan})"))
                            .unwrap_or_else(String::new);
                        format!("{:>5}  {}  {summary}{approved}", line.rev, line.actor)
                    })
                    .collect::<Vec<_>>()
                    .join("\n")
            },
        ),
        C::Undo { flags } => one(&flags, ModCommand::Undo),
        C::Redo { flags } => one(&flags, ModCommand::Redo),
        C::Restore { rev, flags } => one(&flags, ModCommand::Restore { rev }),
        C::Batch { file, flags } => match batch_commands(&flags, file.as_deref()) {
            Ok(commands) => apply(&flags, profile, commands),
            Err(error) => finish::<Reply>(&flags, Err(error), |_| String::new()),
        },
        C::Plan { lines, file, flags } => {
            let commands = if lines.is_empty() {
                batch_commands(&flags, file.as_deref())
            } else {
                text::parse_batch(lines.iter().map(String::as_str))
            };
            let flags = Flags {
                dry_run: true,
                ..flags
            };
            match commands {
                Ok(commands) => apply(&flags, profile, commands),
                Err(error) => finish::<Reply>(&flags, Err(error), |_| String::new()),
            }
        }
        C::Explain {
            code,
            mods,
            file,
            flags,
        } => {
            let answer = service().and_then(|s| {
                let target = target(&flags, profile)?;
                explain::explain(&s, &target, &code, &mods, file.as_deref())
            });
            finish(&flags, answer, |found| {
                let mut lines = vec![format!("{}: {}", found.code, found.mods.join(", "))];
                lines.extend(found.facts.iter().cloned());
                lines.push(
                    "Run this command with --json to see each field that two mods set, each copy of a file and each edit of a patcher."
                        .to_string(),
                );
                lines.join("\n")
            })
        }
        C::Pending { plan_id, flags } => match plan_id {
            Some(id) => finish(
                &flags,
                service().and_then(|s| pending::view(&s.paths, &id)),
                |plan| plans_text(std::slice::from_ref(plan)),
            ),
            None => finish(
                &flags,
                service().and_then(|s| pending::views(&s.paths)),
                |plans| plans_text(plans),
            ),
        },
        C::Approve { plan_id, flags } => {
            let answer = service().and_then(|s| s.approve(&plan_id, caller(&flags), &mut |_| {}));
            finish(&flags, answer, reply_text)
        }
        C::Reject { plan_id, flags } => {
            let answer = service()
                .and_then(|s| pending::reject(&s.paths, &plan_id, caller(&flags), &actor(&flags)));
            finish(&flags, answer, |plan| {
                plans_text(std::slice::from_ref(plan))
            })
        }
        C::Access { change, flags } => {
            let answer = service().and_then(|s| match change.as_deref() {
                Some(word) => {
                    access::change(&s.paths, access::Change::parse(word)?, caller(&flags))
                }
                None => access::Access::read(&s.paths),
            });
            finish(&flags, answer, |access| {
                format!(
                    "AI access: {}. {}{}",
                    access.mode.as_str(),
                    access.mode.sentence(),
                    if access.paused {
                        " AI changes are paused."
                    } else {
                        ""
                    }
                )
            })
        }
        C::Folders {
            library,
            without_old_files,
            keep_downloads,
            flags,
        } => {
            let change = folders::Change {
                library,
                keep_downloads: keep_downloads.map(|word| word == "on"),
                without_old_files,
            };
            // A move shows its progress on one line of standard error.
            let mut shown = false;
            let answer = service().and_then(|s| {
                folders::change(&s.paths, &change, caller(&flags), &mut |step| {
                    if !flags.json {
                        eprint!("\r{} {} of {}", step.stage, step.done, step.total);
                        shown = true;
                    }
                })
            });
            if shown {
                eprintln!();
            }
            finish(&flags, answer, |changed| {
                let folders = &changed.folders;
                let keeping = if folders.keep_downloads {
                    format!(
                        "kjk keeps a copy of each archive that you add in {}.",
                        folders.downloads.display()
                    )
                } else {
                    "kjk keeps no copy of the archives that you add.".to_string()
                };
                let library = folders.library.display();
                let mut lines = vec![
                    if folders.library_exists {
                        format!("The library is in {library}.")
                    } else {
                        format!("The library is in {library}, and that folder is not there.")
                    },
                    keeping,
                ];
                if let Some(moved) = &changed.moved {
                    lines.insert(
                        0,
                        format!(
                            "kjk moved {} from {} to {}.",
                            counted(moved.files as usize, "file"),
                            moved.from.display(),
                            moved.to.display()
                        ),
                    );
                }
                lines.join("\n")
            })
        }
        C::Mcp => match service() {
            Ok(service) => {
                let out: Out = Arc::new(Mutex::new(std::io::stdout()));
                let stdin = std::io::stdin().lock();
                match mcp::serve(
                    &service,
                    Some(&GameChecks),
                    Some(&Tools),
                    env!("CARGO_PKG_VERSION"),
                    stdin,
                    out,
                ) {
                    Ok(()) => ExitCode::SUCCESS,
                    Err(error) => {
                        eprintln!("kjk mod mcp: {error}");
                        ExitCode::from(1)
                    }
                }
            }
            Err(error) => {
                eprintln!("{error}");
                ExitCode::from(2)
            }
        },
        C::Serve { flags } => match service() {
            Ok(service) => {
                let out: Out = Arc::new(Mutex::new(std::io::stdout()));
                let stdin = std::io::stdin().lock();
                let _ = flags;
                let checks = Some(Arc::new(GameChecks) as SharedChecks);
                match serve::serve(&service, checks, env!("CARGO_PKG_VERSION"), stdin, out) {
                    Ok(()) => ExitCode::SUCCESS,
                    Err(error) => {
                        eprintln!("kjk mod serve: {error}");
                        ExitCode::from(1)
                    }
                }
            }
            // The launcher reads this one line with its fixed first word.
            Err(error) => {
                eprintln!("{}", serve::start_error_line(&error));
                ExitCode::from(2)
            }
        },
        C::Watch { flags } => match service() {
            Ok(service) => {
                let out: Out = if flags.json {
                    Arc::new(Mutex::new(std::io::stdout()))
                } else {
                    Arc::new(Mutex::new(PlainChanges))
                };
                let rev = State::read(&service.paths).map_or(0, |state| state.rev);
                serve::watch(&service.paths, &out, rev, serve::Wakes::new());
                ExitCode::SUCCESS
            }
            Err(error) => finish::<Reply>(&flags, Err(error), |_| String::new()),
        },
        C::Report { flags } => {
            let answer = service().and_then(|s| query::report(&s, &target(&flags, profile)?));
            if flags.json {
                // The report quotes mods' text, so each line goes in
                // `untrusted_metadata`.
                let lines = answer.map(|text| {
                    json!({ untrusted::KEY: untrusted::metadata([(
                        "report_lines",
                        json!(text.lines().collect::<Vec<_>>()),
                    )]) })
                });
                finish(&flags, lines, |_| String::new())
            } else {
                finish(&flags, answer, String::clone)
            }
        }
    }
}

pub(crate) fn run_profile(cmd: ProfileManage, profile: Option<&Path>) -> ExitCode {
    use ProfileManage as P;
    let one = |flags: &Flags, command: ModCommand| apply(flags, profile, vec![command]);
    match cmd {
        P::List { flags } => finish(
            &flags,
            service().and_then(|s| query::profiles(&s.paths)),
            |rows| {
                rows.iter()
                    .map(|row| {
                        format!(
                            "{} {}  {} ({}), {}{}",
                            if row.active { "*" } else { " " },
                            row.slug,
                            row.name,
                            game_named(row.game),
                            counted(row.mods, "mod"),
                            if row.locked { ", locked" } else { "" }
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("\n")
            },
        ),
        P::New { name, from, flags } => match flags.game.clone() {
            Some(game) => one(&flags, ModCommand::ProfileNew { name, game, from }),
            None => finish::<Reply>(
                &flags,
                Err(Error::bad("profile new needs --game k1 or --game tsl")),
                |_| String::new(),
            ),
        },
        P::Copy { from, name, flags } => one(&flags, ModCommand::ProfileCopy { from, name }),
        P::Use { slug, flags } => one(&flags, ModCommand::ProfileUse { slug }),
        P::Rename { slug, name, flags } => one(&flags, ModCommand::ProfileRename { slug, name }),
        P::Delete { slug, flags } => one(&flags, ModCommand::ProfileDelete { slug }),
        P::Lock { flags } => one(&flags, ModCommand::Lock { on: true }),
        P::Unlock { flags } => one(&flags, ModCommand::Lock { on: false }),
        P::Export { path, flags } => {
            let path = std::path::absolute(&path).unwrap_or(path);
            let answer = service().and_then(|s| {
                mod_manager::export::export_profile(
                    &s,
                    &target(&flags, profile)?,
                    &path,
                    caller(&flags),
                )
            });
            finish(&flags, answer, |exported| {
                format!(
                    "Exported {} ({}) to {}. {} total, {} outside the library.",
                    exported.profile,
                    game_named(exported.game),
                    exported.path,
                    counted(exported.mods, "mod"),
                    exported.local_mods
                )
            })
        }
        P::Import { path, name, flags } => {
            let path = std::path::absolute(&path).unwrap_or(path);
            one(&flags, ModCommand::ProfileImport { path, name })
        }
    }
}

/// The path that `kjk mod check` checks. A path that exists is checked as
/// before. A bare name that does not exist names a project in "My mods"
/// (`<kjk>/studio/projects/<id>`), or else a profile by its slug.
pub(crate) fn check_target(path: &Path) -> PathBuf {
    if path.exists() || path.components().count() != 1 {
        return path.to_path_buf();
    }
    let Some(paths) = kjk_game::profile::manager_paths() else {
        return path.to_path_buf();
    };
    let name = path.to_string_lossy();
    let folder = paths.projects.join(path);
    let profile = paths.profile(&name);
    if folder.is_dir() {
        folder
    } else if let Ok(Some(project)) = Project::find(&paths, &name) {
        project.folder
    } else if profile.is_file() {
        profile
    } else {
        path.to_path_buf()
    }
}

/// The commands of a batch file ([`Service::batch_file`]), or of standard
/// input.
fn batch_commands(flags: &Flags, file: Option<&Path>) -> mod_manager::Result<Vec<ModCommand>> {
    if let Some(file) = file {
        return service()?.batch_file(file, caller(flags));
    }
    let text = std::io::stdin()
        .lock()
        .lines()
        .collect::<std::io::Result<Vec<_>>>()
        .map_err(|error| Error::io("standard input", error))?
        .join("\n");
    text::parse_batch(text.lines())
}

/// The issues that need the game install: failed TSLPatcher mods (M107),
/// models and pictures that kjk cannot convert (M209),
/// files that kjk found in the game folder (M205), and mods whose files
/// replace other mods' files (M202, M207 and M208).
fn deep_issues(paths: &Paths, profile: &vfs::profile::Profile) -> mod_manager::Result<Vec<Issue>> {
    let discovery = kjk_game::discover();
    if discovery.get(profile.game).is_none() {
        return Err(Error::new(
            ErrorCode::GameNotFound,
            own!(
                "kjk cannot run the full check, because {} is not installed or kjk cannot find its folder.",
                issues::game_name(profile.game)
            ),
        )
        .hints(
            "kjk installs shows the game folders that kjk finds",
            "ask the player to choose the game's folder in the launcher's Settings → Games",
        ));
    }
    let failed = |error: String| Error::new(ErrorCode::Io, error);
    let install = crate::model_numbers::open(&discovery, paths, profile).map_err(failed)?;
    let mut found = issues::patch_failures(install.patch_failures().iter().map(|failure| {
        (
            failure.layer.as_str(),
            failure.panicked,
            failure.error.as_str(),
        )
    }));
    let failures = install.asset_failures().iter();
    found.extend(issues::asset_failures(
        failures.map(|failed| (failed.layer.as_str(), &failed.failure)),
    ));
    found.extend(issues::purity(&install.purity()));
    if let (Ok(base), Some(mount)) = (install.base(), install.profile_mount()) {
        let mut cache = DigestCache::load(paths.cache().join("digests.json"));
        found.extend(issues::shadow_report(base, mount, &mut cache));
        cache.save();
    }
    Ok(found)
}

/// Writes `watch`'s change messages as plain lines.
struct PlainChanges;

impl std::io::Write for PlainChanges {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        // A write error means that the reader went away, so `watch` stops.
        let mut out = std::io::stdout().lock();
        for line in String::from_utf8_lossy(bytes).lines() {
            if let Ok(change) = serde_json::from_str::<Value>(line) {
                writeln!(
                    out,
                    "Revision {} by {}: {}",
                    change["rev"],
                    change["actor"].as_str().unwrap_or(""),
                    change["untrusted_metadata"]["summary"]
                        .as_str()
                        .unwrap_or("")
                )?;
            }
        }
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        std::io::stdout().flush()
    }
}
