//! The player's mod commands of `kjk mod` and `kjk profile` (plan section
//! 9.2). Each command goes through the mod service (`mod_manager`), so the
//! launcher, the command line and an AI use one set of rules.
//!
//! Every command takes `--json`. A change also takes `--actor`,
//! `--expect-rev` and `--dry-run`. The exit code is 0 when the command
//! worked and 2 when it was refused. A refused command names a stable
//! `error_code`, such as `REV_CONFLICT`.

use std::io::{BufRead, IsTerminal};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::{Arc, Mutex};

use mod_manager::bus::DEFAULT_ACTOR;
use mod_manager::issues::{self, DigestCache, Issue};
use mod_manager::serve::{self, Out};
use mod_manager::store::State;
use mod_manager::{
    Error, ErrorCode, ModCommand, Paths, Place, Reply, Request, Service, Target, query, text,
};
use serde::Serialize;
use serde_json::{Value, json};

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
    /// KJK_ACTOR variable, or "Command line".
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
    /// Switch a part of the game on or off: ja, override or workshop.
    Foundation {
        #[arg(value_parser = ["ja", "override", "workshop"])]
        part: String,
        #[arg(value_parser = ["on", "off"])]
        state: String,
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
    /// List the profile's issues. Without --quick, kjk also opens the game
    /// install, applies the TSLPatcher mods and compares the mods' files.
    Issues {
        /// Check only the profile and the mods' manifests.
        #[arg(long)]
        quick: bool,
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
    /// Take back the newest change.
    Undo {
        #[command(flatten)]
        flags: Flags,
    },
    /// Apply the newest taken-back change again.
    Redo {
        #[command(flatten)]
        flags: Flags,
    },
    /// Put every profile back as it was at a revision.
    Restore {
        rev: u64,
        #[command(flatten)]
        flags: Flags,
    },
    /// Apply text commands from a file, or from standard input, as one
    /// revision. Each line is one command, such as `move k1cp after k1r`.
    /// Lines that start with # are skipped, and so are `begin` and `end`.
    Batch {
        #[arg(long)]
        file: Option<PathBuf>,
        #[command(flatten)]
        flags: Flags,
    },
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
}

/// The service on the kjk folder, with the Default profiles made.
fn service() -> mod_manager::Result<Service> {
    let paths = Paths::from_env().ok_or_else(|| {
        Error::new(
            ErrorCode::Io,
            "kjk cannot find its folder. Set KJK_HOME, or run kjk once.",
        )
    })?;
    mod_manager::store::ensure_defaults(&paths, &[vfs::Game::Kotor1, vfs::Game::Kotor2])?;
    Ok(Service::new(paths))
}

/// The profile that the global --profile flag and --game name. --profile
/// takes a slug, or the path of a profile in the profiles folder.
fn target(flags: &Flags, profile: Option<&Path>) -> mod_manager::Result<Target> {
    let profile = match profile {
        None => None,
        Some(path) => {
            let in_profiles = Paths::from_env()
                .is_some_and(|paths| path.parent() == Some(paths.profiles().as_path()));
            let stem = path
                .file_stem()
                .map(|stem| stem.to_string_lossy().into_owned())
                .filter(|_| in_profiles);
            match mod_manager::slug::named_by(path).or(stem) {
                Some(slug) => Some(slug),
                None => {
                    return Err(Error::bad(format!(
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

/// Environment variables that AI coding tools set in the shells that they
/// run. A command run from such a shell is never a person's.
const AI_MARKERS: [&str; 6] = [
    "CLAUDECODE",
    "CLAUDE_CODE_ENTRYPOINT",
    "CODEX_SANDBOX",
    "CODEX_SANDBOX_NETWORK_DISABLED",
    "GEMINI_CLI",
    "CURSOR_AGENT",
];

/// Who sends the request. A command counts as a person's when it has no
/// --actor and no KJK_ACTOR, when its input or its output is a terminal,
/// and when no AI tool runs it. So `kjk mod batch < file` typed by a person
/// counts as a person's.
fn actor(flags: &Flags) -> (String, bool) {
    let named = flags.actor.clone().or_else(|| {
        std::env::var("KJK_ACTOR")
            .ok()
            .filter(|actor| !actor.is_empty())
    });
    let terminal = std::io::stdin().is_terminal() || std::io::stdout().is_terminal();
    let ai = AI_MARKERS
        .iter()
        .any(|name| std::env::var_os(name).is_some_and(|value| !value.is_empty()));
    let person = named.is_none() && terminal && !ai;
    (named.unwrap_or_else(|| DEFAULT_ACTOR.to_string()), person)
}

/// `count` and `noun`, with the noun in the plural unless the count is 1.
fn counted(count: usize, noun: &str) -> String {
    if count == 1 {
        format!("1 {noun}")
    } else {
        format!("{count} {noun}s")
    }
}

/// Prints the answer and answers the exit code.
fn finish<T: Serialize>(
    flags: &Flags,
    answer: mod_manager::Result<T>,
    text: impl FnOnce(&T) -> String,
) -> ExitCode {
    match answer {
        Ok(answer) => {
            if flags.json {
                let value = serde_json::to_value(&answer).unwrap_or(Value::Null);
                let value = match value {
                    Value::Object(mut fields) => {
                        fields.entry("ok").or_insert(Value::Bool(true));
                        Value::Object(fields)
                    }
                    other => json!({ "ok": true, "items": other }),
                };
                outln!("{value}");
            } else {
                outln!("{}", text(&answer));
            }
            ExitCode::SUCCESS
        }
        Err(error) => {
            if flags.json {
                let mut value = serde_json::to_value(&error).unwrap_or(Value::Null);
                if let Value::Object(fields) = &mut value {
                    fields.insert("ok".into(), Value::Bool(false));
                }
                outln!("{value}");
            } else {
                eprintln!("{}: {}", error.code.as_str(), error.message);
                if let Some(hint) = &error.hint {
                    eprintln!("Try: {hint}");
                }
            }
            ExitCode::from(2)
        }
    }
}

/// Applies `commands` as one request.
fn apply(flags: &Flags, profile: Option<&Path>, commands: Vec<ModCommand>) -> ExitCode {
    let answer = (|| {
        let service = service()?;
        let (actor, person) = actor(flags);
        let request = Request {
            commands,
            target: target(flags, profile)?,
            actor: Some(actor),
            expect_rev: flags.expect_rev,
            dry_run: flags.dry_run,
            person,
        };
        service.apply(&request, &mut |_| {})
    })();
    finish(flags, answer, reply_text)
}

fn reply_text(reply: &Reply) -> String {
    let mut lines = Vec::new();
    match (reply.changed, reply.dry_run) {
        (false, _) => lines.push(format!(
            "Nothing changed. The newest revision is {}.",
            reply.rev
        )),
        (true, true) => lines.push("This would change the mods. Nothing was written.".to_string()),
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
    if reply.applies_on_next_start {
        lines.push("kjk is running. The change applies when kjk starts next.".to_string());
    }
    lines.join("\n")
}

fn issue_line(issue: &Issue) -> String {
    let severity = match issue.severity {
        issues::Severity::Problem => "problem",
        issues::Severity::Warning => "warning",
    };
    format!("{} {severity}: {}", issue.code, issue.title)
}

fn issues_text(found: &[Issue]) -> String {
    if found.is_empty() {
        return "No issues.".to_string();
    }
    let mut lines = Vec::new();
    for issue in found {
        lines.push(issue_line(issue));
        if let Some(paused) = &issue.paused {
            lines.push(format!(
                "  kjk pauses {paused}, and the game starts without it."
            ));
        }
        for fix in &issue.fixes {
            lines.push(format!(
                "  {}: kjk mod {}",
                fix.label,
                fix.commands.join(" ; kjk mod ")
            ));
        }
    }
    lines.join("\n")
}

pub(crate) fn run(cmd: ManageCommand, profile: Option<&Path>) -> ExitCode {
    use ManageCommand as C;
    let one = |flags: &Flags, command: ModCommand| apply(flags, profile, vec![command]);
    // A command whose words the text parser reads, as `kjk mod batch` does.
    let by_words = |flags: &Flags, words: &[String]| match text::parse_words(words) {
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
                            format!("{}: {name} ({slug}). {}", game.game, health.line)
                        }
                        _ => format!("{}: no active profile", game.game),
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
                    listing.game,
                    listing.rev,
                    listing.health.line,
                    if listing.locked {
                        ". Locked for a playthrough."
                    } else {
                        ""
                    }
                )];
                for (n, row) in listing.mods.iter().enumerate() {
                    let mut line = format!(
                        "{:>3}. {} {} ({})",
                        n + 1,
                        if row.enabled { "[on] " } else { "[off]" },
                        row.name,
                        row.kind
                    );
                    if let Some(option) = &row.option {
                        line.push_str(&format!(", option {option}"));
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
                    lines.push(line);
                }
                lines.join("\n")
            })
        }
        C::Inspect { path, flags } => {
            let answer = service().and_then(|s| {
                mod_manager::import::inspect(&s.paths, &path, Default::default(), &mut |_| {})
            });
            finish(&flags, answer, |found| {
                let value = serde_json::to_value(found).unwrap_or(Value::Null);
                let mut lines = vec![format!("{} ({})", found.name, found.id)];
                for key in ["kind", "version", "game", "files", "bytes"] {
                    if let Some(field) = value.get(key).filter(|field| !field.is_null()) {
                        lines.push(format!(
                            "  {key}: {}",
                            field
                                .as_str()
                                .map_or_else(|| field.to_string(), str::to_string)
                        ));
                    }
                }
                for option in &found.options {
                    lines.push(format!("  option: {}", option.name));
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
            let at = if at == "end" {
                mod_manager::At::End
            } else {
                mod_manager::At::Suggested
            };
            one(
                &flags,
                ModCommand::Add {
                    path,
                    option,
                    off,
                    at,
                },
            )
        }
        C::Enable { name, flags } => one(&flags, ModCommand::Enable { name }),
        C::Disable { name, flags } => one(&flags, ModCommand::Disable { name }),
        C::Move {
            name,
            place,
            other,
            flags,
        } => {
            let to = match (place.as_str(), other) {
                ("before", Some(other)) => Place::Before(other),
                ("after", Some(other)) => Place::After(other),
                ("top", None) => Place::Top,
                ("bottom", None) => Place::Bottom,
                _ => {
                    return finish::<Reply>(
                        &flags,
                        Err(Error::bad(
                            "write move <mod> before <mod>, after <mod>, top or bottom",
                        )),
                        |_| String::new(),
                    );
                }
            };
            one(&flags, ModCommand::Move { name, to })
        }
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
        } => by_words(&flags, &["keep".into(), name, place, other]),
        C::Foundation { part, state, flags } => {
            by_words(&flags, &["foundation".into(), part, state])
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
                        return "The library is empty.".to_string();
                    }
                    rows.iter()
                        .map(|row| {
                            let used = match row.used_by.as_slice() {
                                [] => "used by no profile".to_string(),
                                profiles => format!("used by {}", profiles.join(", ")),
                            };
                            format!(
                                "{}  {}  {}  {:.1} MB  {used}",
                                row.entry.key(),
                                row.entry.name,
                                row.entry.layer_kind,
                                row.entry.bytes as f64 / 1e6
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
            let answer = service().and_then(|s| {
                let listing = query::list(&s, &target(&flags, profile)?)?;
                let mut found = listing.issues;
                if !quick {
                    found.extend(deep_issues(&s.paths, &listing.profile)?);
                }
                let mut seen = std::collections::BTreeSet::new();
                found.retain(|issue| seen.insert(issue.key()));
                Ok(found)
            });
            finish(&flags, answer, |found| issues_text(found))
        }
        C::History { count, flags } => finish(
            &flags,
            service().and_then(|s| query::history(&s.paths, count)),
            |revisions| {
                if revisions.is_empty() {
                    return "No changes yet.".to_string();
                }
                revisions
                    .iter()
                    .map(|revision| {
                        format!(
                            "{:>5}  {}  {}",
                            revision.rev, revision.actor, revision.summary
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("\n")
            },
        ),
        C::Undo { flags } => one(&flags, ModCommand::Undo),
        C::Redo { flags } => one(&flags, ModCommand::Redo),
        C::Restore { rev, flags } => one(&flags, ModCommand::Restore { rev }),
        C::Batch { file, flags } => match batch_commands(file.as_deref()) {
            Ok(commands) => apply(&flags, profile, commands),
            Err(error) => finish::<Reply>(&flags, Err(error), |_| String::new()),
        },
        C::Serve { flags } => match service() {
            Ok(service) => {
                let out: Out = Arc::new(Mutex::new(std::io::stdout()));
                let stdin = std::io::stdin().lock();
                let _ = flags;
                match serve::serve(&service, env!("CARGO_PKG_VERSION"), stdin, out) {
                    Ok(()) => ExitCode::SUCCESS,
                    Err(error) => {
                        eprintln!("kjk mod serve: {error}");
                        ExitCode::from(1)
                    }
                }
            }
            Err(error) => finish::<Reply>(&flags, Err(error), |_| String::new()),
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
            let answer = service().and_then(|s| report(&s, &target(&flags, profile)?));
            finish(
                &flags,
                answer.map(|text| json!({ "report": text })),
                |value| value["report"].as_str().unwrap_or("").to_string(),
            )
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
                            row.game,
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
    }
}

/// The path that `kjk mod check` checks. A path that exists is checked as
/// before. A bare name that does not exist names a project in "My mods"
/// (`<kjk>/studio/projects/<id>`), or else a profile by its slug.
pub(crate) fn check_target(path: &Path) -> PathBuf {
    if path.exists() || path.components().count() != 1 {
        return path.to_path_buf();
    }
    let Some(paths) = Paths::from_env() else {
        return path.to_path_buf();
    };
    let project = paths.projects.join(path);
    let profile = paths.profile(&path.to_string_lossy());
    if project.is_dir() {
        project
    } else if profile.is_file() {
        profile
    } else {
        path.to_path_buf()
    }
}

/// The commands of a batch file, or of standard input.
fn batch_commands(file: Option<&Path>) -> mod_manager::Result<Vec<ModCommand>> {
    let text = match file {
        Some(file) => {
            std::fs::read_to_string(file).map_err(|error| Error::io(file.display(), error))?
        }
        None => std::io::stdin()
            .lock()
            .lines()
            .collect::<std::io::Result<Vec<_>>>()
            .map_err(|error| Error::io("standard input", error))?
            .join("\n"),
    };
    let commands: Vec<ModCommand> = text
        .lines()
        .map(str::trim)
        .filter(|line| {
            !line.is_empty() && !line.starts_with('#') && !matches!(*line, "begin" | "end")
        })
        .map(|line| {
            text::parse(line).map_err(|error| Error::bad(format!("{line}: {}", error.message)))
        })
        .collect::<mod_manager::Result<_>>()?;
    if commands.is_empty() {
        return Err(Error::bad("the batch has no commands"));
    }
    Ok(commands)
}

/// The issues that need the game install: failed TSLPatcher mods (M107),
/// files that kjk found in the game folder (M205), and mods whose files
/// replace other mods' files (M202, M207 and M208).
fn deep_issues(paths: &Paths, slug: &str) -> mod_manager::Result<Vec<Issue>> {
    let failed = |error: String| Error::new(ErrorCode::Io, error);
    let loaded =
        kjk_game::profile::LoadedProfile::from_file(&paths.profile(slug)).map_err(failed)?;
    let install = kjk_game::installs::open_with_profile(
        &kjk_game::discover(),
        loaded.profile.game,
        &loaded,
        None,
    )
    .map_err(failed)?;
    let mut found = issues::patch_failures(install.patch_failures().iter().map(|failure| {
        (
            failure.layer.as_str(),
            failure.panicked,
            failure.error.as_str(),
        )
    }));
    found.extend(issues::purity(&install.purity()));
    if let (Ok(base), Some(mount)) = (install.base(), install.profile_mount()) {
        let mut cache = DigestCache::load(paths.cache().join("digests.json"));
        found.extend(issues::shadow_report(
            base,
            mount,
            &loaded.profile,
            &mut cache,
        ));
        cache.save();
    }
    Ok(found)
}

/// The Markdown report of the profile `target`.
fn report(service: &Service, target: &Target) -> mod_manager::Result<String> {
    let listing = query::list(service, target)?;
    let history = query::history(&service.paths, 10)?;
    let mut out = format!(
        "# kjk mods report\n\nProfile: {} ({}), {}. Revision {}. {}\n\n## Mods\n\n",
        listing.name, listing.profile, listing.game, listing.rev, listing.health.line
    );
    for (n, row) in listing.mods.iter().enumerate() {
        out.push_str(&format!(
            "{}. {} ({}){}{}\n",
            n + 1,
            row.name,
            row.kind,
            if row.enabled { "" } else { ", off" },
            row.library
                .as_deref()
                .map(|key| format!(", {key}"))
                .unwrap_or_else(String::new)
        ));
    }
    out.push_str("\n## Issues\n\n");
    out.push_str(&issues_text(&listing.issues));
    out.push_str("\n\n## Newest changes\n\n");
    for revision in history {
        out.push_str(&format!(
            "- Revision {} by {}: {}\n",
            revision.rev, revision.actor, revision.summary
        ));
    }
    Ok(out)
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
                    change["summary"].as_str().unwrap_or("")
                )?;
            }
        }
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        std::io::stdout().flush()
    }
}
