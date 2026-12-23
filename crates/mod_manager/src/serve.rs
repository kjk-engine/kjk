//! `kjk mod serve` and `kjk mod watch` (plan sections 5.3 and 5.5).
//!
//! `serve` speaks JSON, one message per line. It first writes a `hello`
//! message with the protocol version. Then it answers each request line with
//! a `reply` message that has the request's `id`. Long work sends `progress`
//! messages first. Whenever any program changes the mods, it writes a
//! `change` message within 250 milliseconds. Whenever kjk starts or stops,
//! starts or ends a game, or the AI access, the waiting plans or the
//! connected clients change, it writes a `state` message within 250
//! milliseconds ([`live::LiveState`]).
//!
//! A request is an object with `op` and an optional `id`:
//! - `hello` with `client` and `actor`. The launcher sends
//!   `"client": "launcher"`, and its requests count as the player's, with
//!   the actor "You". A launcher session refuses any other actor, and
//!   `serve` refuses the launcher's `hello` when an AI coding tool started
//!   it. While the launcher is connected, `live.json` says that the
//!   launcher is open. Any other client counts as an AI unless its actor is
//!   "You", "kjk Studio" or "Steam Workshop" (plan section 5.5), and the
//!   connection is one AI session.
//! - `apply` with `commands` (the JSON of [`ModCommand`]s), and optionally
//!   `profile`, `game`, `actor`, `expect_rev` and `dry_run`.
//! - `run` with `line`, one text command such as `enable tslrcm`, and the
//!   same optional keys as `apply`.
//! - `begin` and `end`. The commands of the `apply` and `run` requests
//!   between them apply as one revision at `end`, all or none of them. When
//!   any request fails while the batch is open, the batch refuses the rest,
//!   and `end` applies nothing.
//! - `pending` (`plan_id`), `approve` (`plan_id`) and `reject` (`plan_id`).
//!   Only the launcher may approve or reject a plan.
//! - `access` with an optional `change`: `allow`, `ask`, `off`, `pause` or
//!   `resume`.
//! - `status`, `list`, `library` (`unused`), `profiles`, `history`
//!   (`count`), `issues`, `explain` (`code`, `mods` and an optional `file`) and
//!   `inspect` (`path`). `issues` never runs the full check.
//! - `patch_values` with `mods`, the names of two mods, which lists the fields
//!   that the two mods set to different values ([`crate::patch::view`]). The
//!   command `patch` then makes a mod with the chosen values.
//! - `check`, which runs the full check of a profile with the game install
//!   and keeps what it found, as `kjk mod issues` does. The reply has the
//!   `profile` and its new `health`, and `list` then returns the new
//!   warnings. The check can take a minute. It runs on a thread of its own,
//!   so replies to later requests can come before its reply
//!   ([`crate::checker`]). The error code `GAME_NOT_FOUND` means that kjk
//!   cannot find the game, and the issues then stay as they were. When the
//!   input ends, `serve` first finishes the checks that a client asked for.
//! - `files` (`query`), which searches the names of the mods' files.
//! - `my_mods`, which lists the mods in My mods ([`crate::projects::MyMod`]).
//! - `profile_export` with `path`, the `.kjkprofile` file to write
//!   ([`crate::export`]).
//! - `folders` with an optional `library` (a folder to move the library to)
//!   and `keep_downloads` (`true` or `false`). Only the player may change
//!   them ([`crate::folders`]). kjk refuses a move with `LIBRARY_MISSING`
//!   when it finds no files in the old library and profiles use mods from
//!   it. With `without_old_files` set to `true`, the move goes on.

use std::io::{self, BufRead, Write};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::Deserialize;
use serde_json::{Value, json};

use crate::access::{self, Caller};
use crate::bus::{ModCommand, Request, Service, Target};
use crate::checker::{Checker, SharedChecks};
use crate::import;
use crate::lines::{self, Lines};
use crate::live::{self, ClientFlag};
use crate::store::{self, Revision, State};
use crate::{
    Error, Paths, Result, Words, explain, folders, own, patch, pending, projects, query, text,
    untrusted,
};

/// The version of the protocol. A client that does not know it shows a
/// short message instead of the manager.
pub const PROTOCOL: u32 = 1;

/// The first word of the one line that `kjk mod serve` writes to standard
/// error when it cannot start. The launcher reads it to tell a service that
/// failed from a kjk that has no `mod serve`, without reading the wording of
/// the command-line parser.
pub const START_ERROR: &str = "SERVICE_ERROR:";

/// The line that `kjk mod serve` writes to standard error when it cannot
/// start because of `error`, such as
/// `SERVICE_ERROR: IO: kjk cannot find its folder. Set KJK_HOME, or run kjk once.`
/// It is always one line.
pub fn start_error_line(error: &Error) -> String {
    let mut line = format!("{START_ERROR} {}: {}", error.code.as_str(), error.message);
    if let Some(hint) = &error.hint {
        line.push_str(&format!(" Try: {hint}"));
    }
    line.replace(['\r', '\n'], " ")
}

/// What this service can do beyond protocol 1 as M2 built it. The `hello`
/// message lists them, so that a client knows what to expect without a new
/// protocol version.
/// - `touched_profiles`: `history` lines and `change` messages list the
///   profiles that each change touched.
/// - `start_error`: a service that cannot start writes one line that
///   starts with [`START_ERROR`] to standard error.
/// - `playing`: `status` says which game kjk plays, and with which profile.
/// - `state`: the service sends `state` messages ([`live::LiveState`]).
/// - `folders`: the `folders` request reads and changes the mods folders.
/// - `groups`: `list` sends the profile's `groups`, and the commands
///   `group_new`, `group_rename`, `group_remove`, `group_add` and `ungroup`
///   change them.
/// - `titles`: each row of `list` has the mod's display title in
///   `untrusted_metadata`, and `title_from` says where the title comes from.
/// - `pair_warnings`: a profile has at most one issue with each code for
///   the same mods. An issue lists its files in `untrusted_metadata.files`,
///   and `file_count` says how many files it names. `explain` takes an
///   optional `file`.
/// - `issue_bodies`: each issue has a `body` in `untrusted_metadata`, the
///   second line of its card. A path on this computer goes in `path`, and
///   the error text of a mod's file or installer goes in `error`, so the
///   title and the body never show them.
/// - `file_search`: the `files` request searches the names of the files in
///   the mods of a profile.
/// - `ignore_warnings`: the commands `ignore` and `unignore` hide or show
///   any `M2xx` warning for a set of mods until one of them changes.
/// - `touched_mods`: `history` lines and `change` messages list the mods
///   that each change touched in `mods`.
/// - `profile_export_import`: the `profile_export` request writes a
///   `.kjkprofile` file, and the `profile_import` command imports one.
/// - `play_game`: `kjk --game k1` and `kjk --game tsl` open the main menu of
///   that game.
/// - `check`: the `check` request runs the full check of a profile.
/// - `game_setup`: `list` sends the block `setup` ([`crate::setup`]). The
///   commands `combat_mode`, `workshop_item` and `workshop_move` change it,
///   beside `foundation`. The reply to a change or a dry run lists the mods
///   that the change pauses in `pauses`, and those that it brings back in
///   `resumes`.
/// - `library_missing`: `folders` says in `library_exists` whether the
///   library folder is there, and a move away from a missing library is
///   refused with `LIBRARY_MISSING` unless `without_old_files` is `true`.
/// - `my_mods`: the `my_mods` request lists the mods in My mods, and the
///   commands `kjk mod new`, `preview` and `try` make, draw and try a mod.
pub const FEATURES: &[&str] = &[
    "touched_profiles",
    "start_error",
    "playing",
    "state",
    "folders",
    "groups",
    "titles",
    "pair_warnings",
    "issue_bodies",
    "file_search",
    "ignore_warnings",
    "touched_mods",
    "profile_export_import",
    "play_game",
    "check",
    "game_setup",
    "library_missing",
    "my_mods",
];

/// How often the watcher reads the revision, in addition to the file
/// system's events.
pub const POLL: Duration = Duration::from_millis(250);

/// How many times the watcher tries again to read a revision file that
/// exists but cannot be read, before it skips that revision.
const READ_TRIES: u32 = 8;

/// Where messages go. Each message is written as one whole line.
pub type Out = Arc<Mutex<dyn Write + Send>>;

/// Writes `message` as one line. It fails when the reader went away, for
/// example when `kjk mod watch` writes into `head -n 1`.
pub(crate) fn send(out: &Out, message: &Value) -> io::Result<()> {
    let mut out = out
        .lock()
        .map_err(|_| io::Error::other("another thread failed while it wrote"))?;
    writeln!(out, "{message}")?;
    out.flush()
}

#[derive(Deserialize, Default)]
struct Message {
    #[serde(default)]
    id: Value,
    #[serde(default)]
    op: String,
    #[serde(default)]
    client: Option<String>,
    /// The commands of `apply`. They are read in [`commands_of`], so that a
    /// command that kjk cannot read fails only its own request.
    #[serde(default)]
    commands: Vec<Value>,
    #[serde(default)]
    line: Option<String>,
    #[serde(flatten)]
    target: Target,
    #[serde(default)]
    actor: Option<String>,
    #[serde(default)]
    expect_rev: Option<u64>,
    #[serde(default)]
    dry_run: bool,
    #[serde(default)]
    unused: bool,
    #[serde(default)]
    count: Option<usize>,
    #[serde(default)]
    path: Option<std::path::PathBuf>,
    #[serde(default)]
    plan_id: Option<String>,
    #[serde(default)]
    code: Option<String>,
    #[serde(default)]
    mods: Vec<String>,
    /// The file of `explain`.
    #[serde(default)]
    file: Option<String>,
    #[serde(default)]
    change: Option<String>,
    #[serde(default)]
    library: Option<std::path::PathBuf>,
    #[serde(default)]
    keep_downloads: Option<bool>,
    #[serde(default)]
    without_old_files: bool,
    /// The text of `files`.
    #[serde(default)]
    query: Option<String>,
}

/// One client's session.
struct Session<'a> {
    service: &'a Service,
    out: Out,
    checks: Option<SharedChecks>,
    /// The thread of the full checks, after the first `check` request.
    checker: Option<Checker>,
    actor: String,
    /// Whether the client is the launcher, whose requests are always the
    /// player's.
    launcher: bool,
    /// The connection's AI session.
    session: String,
    /// The request that `begin` started, while it collects commands.
    batch: Option<Request>,
    /// Why a request of the open batch failed. The batch then applies
    /// nothing.
    failed: Option<Words>,
    /// The launcher's mark in `<kjk>/mods/clients/`.
    flag: Option<ClientFlag>,
}

/// Sets `into` to `from`. Two different values are refused, because the
/// requests of one batch apply as one revision.
fn merge<T: PartialEq + Clone>(into: &mut Option<T>, from: &Option<T>, what: &str) -> Result<()> {
    match (into.as_ref(), from) {
        (_, None) => Ok(()),
        (Some(old), Some(new)) if old != new => Err(Error::bad(own!(
            "the open batch already has another {what}"
        ))
        .hint("send end, then send this request on its own")),
        _ => {
            *into = from.clone();
            Ok(())
        }
    }
}

impl Session<'_> {
    /// Adds the message's commands, target, actor, revision and dry run to
    /// `request`.
    fn add(request: &mut Request, message: &Message, commands: Vec<ModCommand>) -> Result<()> {
        merge(
            &mut request.target.profile,
            &message.target.profile,
            "profile",
        )?;
        merge(&mut request.target.game, &message.target.game, "game")?;
        merge(&mut request.actor, &message.actor, "actor")?;
        merge(&mut request.expect_rev, &message.expect_rev, "expect_rev")?;
        request.dry_run |= message.dry_run;
        request.commands.extend(commands);
        Ok(())
    }

    /// Applies the message's commands, or queues them while a batch is open.
    /// `commands` is what the message's commands are, or why they cannot be
    /// read.
    fn apply(&mut self, message: &Message, commands: Result<Vec<ModCommand>>) -> Result<Value> {
        if let Some(batch) = self.batch.as_mut() {
            if let Some(why) = &self.failed {
                return Err(refused_batch(why.clone()));
            }
            // [`Session::settle`] marks the batch as failed.
            let again = "send end, which applies nothing, then send the batch again";
            let commands = commands.map_err(|error| error.hint(again))?;
            Session::add(batch, message, commands).map_err(|error| error.hint(again))?;
            return Ok(json!({ "queued": batch.commands.len() }));
        }
        let mut request = Request::default();
        Session::add(&mut request, message, commands?)?;
        self.run(&message.id, request)
    }

    /// Marks the open batch as failed when `answer` is an error, so that
    /// `end` applies nothing. Every request counts, also one whose line kjk
    /// could not read.
    fn settle<T>(&mut self, answer: Result<T>) -> Result<T> {
        if let Err(error) = &answer
            && self.batch.is_some()
            && self.failed.is_none()
        {
            self.failed = Some(error.message.clone());
        }
        answer
    }

    fn run(&self, id: &Value, mut request: Request) -> Result<Value> {
        if self.launcher && (request.actor.as_deref()).is_some_and(|actor| actor != access::PERSON)
        {
            return Err(Error::bad(
                "The launcher's session records the actor You, so a request in it cannot name another actor.",
            ));
        }
        request.actor.get_or_insert_with(|| self.actor.clone());
        request.caller = self.caller_of(request.actor.as_deref());
        if request.caller == Caller::Ai {
            request.session = Some(self.session.clone());
        }
        let mut progress = |step: import::Progress| self.progress(id, &step);
        to_value(self.service.apply(&request, &mut progress)?)
    }

    /// Asks the thread of the full checks to check the profile of `message`.
    /// That thread sends the reply.
    fn check(&mut self, message: &Message) -> Result<()> {
        let slug = self.service.resolve(&message.target)?;
        let checker = match self.checker.take() {
            Some(checker) => checker,
            None => {
                let checks = (self.checks.clone())
                    .ok_or_else(|| Error::bad("This program cannot run the full check."))?;
                Checker::start(&self.service.paths, checks, self.out.clone())?
            }
        };
        let ai = self.reads_as_ai();
        self.checker
            .insert(checker)
            .ask(message.id.clone(), slug, ai);
        Ok(())
    }

    fn handle(&mut self, message: Message) -> Result<Value> {
        let service = self.service;
        let paths = &service.paths;
        match message.op.as_str() {
            "hello" => {
                let launcher = message.client.as_deref() == Some(live::LAUNCHER);
                if launcher {
                    if service.in_ai_tool {
                        return Err(access::in_ai_tool_refusal());
                    }
                    if let Some(actor) = (message.actor.as_deref()).filter(|a| *a != access::PERSON)
                    {
                        return Err(Error::bad(own!(
                            "The launcher's session records the actor You, so it refuses the actor {}.",
                            text::quote(actor)
                        )));
                    }
                    self.actor = access::PERSON.to_string();
                    if self.flag.is_none() {
                        self.flag =
                            ClientFlag::hold(paths, live::LAUNCHER, live::LAUNCHER, None).ok();
                    }
                } else {
                    // A client that was the launcher is the launcher no
                    // more, so its mark and its actor go.
                    if self.launcher {
                        self.actor = crate::bus::DEFAULT_ACTOR.to_string();
                    }
                    self.flag = None;
                    if let Some(actor) = &message.actor {
                        self.actor = untrusted::clean(actor);
                    }
                }
                self.launcher = launcher;
                let person = self.caller_of(None).is_person();
                Ok(json!({ "protocol": PROTOCOL, "person": person, "session": self.session }))
            }
            "apply" => self.apply(&message, commands_of(&message.commands)),
            "run" => {
                let command = (message.line.as_deref())
                    .ok_or_else(|| Error::bad("run needs a line"))
                    .and_then(text::parse);
                self.apply(&message, command.map(|command| vec![command]))
            }
            "begin" => {
                if self.batch.is_some() {
                    return Err(Error::bad("a batch is already open"));
                }
                let mut batch = Request::default();
                Session::add(&mut batch, &message, Vec::new())?;
                self.batch = Some(batch);
                self.failed = None;
                Ok(json!({ "batch": true }))
            }
            "end" => {
                let mut batch = self
                    .batch
                    .take()
                    .ok_or_else(|| Error::bad("no batch is open"))?;
                if let Some(why) = self.failed.take() {
                    return Err(refused_batch(why));
                }
                Session::add(&mut batch, &message, Vec::new())?;
                self.run(&message.id, batch)
            }
            "pending" => match message.plan_id.as_deref() {
                Some(id) => to_value(pending::view(paths, id)?),
                None => to_value(pending::views(paths)?),
            },
            "approve" => {
                let id = plan_id(&message)?;
                let mut progress = |step: import::Progress| self.progress(&message.id, &step);
                to_value(service.approve(id, self.caller_of(None), &mut progress)?)
            }
            "reject" => to_value(pending::reject(
                paths,
                plan_id(&message)?,
                self.caller_of(None),
                &self.actor,
            )?),
            "access" => match message.change.as_deref() {
                Some(word) => to_value(access::change(
                    paths,
                    access::Change::parse(word)?,
                    self.caller_of(None),
                )?),
                None => to_value(access::Access::read(paths)?),
            },
            "folders" => {
                let change = folders::Change {
                    library: message.library.clone(),
                    keep_downloads: message.keep_downloads,
                    without_old_files: message.without_old_files,
                };
                let mut progress = |step: import::Progress| self.progress(&message.id, &step);
                to_value(folders::change(
                    paths,
                    &change,
                    self.caller_of(None),
                    &mut progress,
                )?)
            }
            "status" => to_value(query::status(paths)?),
            "list" => to_value(query::list(self.service, &message.target)?),
            "library" => to_value(query::library(paths, message.unused)?),
            "profiles" => to_value(query::profiles(paths)?),
            "my_mods" => to_value(projects::my_mods(paths)),
            "history" => to_value(query::history_lines(paths, message.count.unwrap_or(20))?),
            "issues" => to_value(query::issues(self.service, &message.target, None)?),
            "files" => {
                let query =
                    (message.query.as_deref()).ok_or_else(|| Error::bad("files needs a query"))?;
                to_value(query::files(self.service, &message.target, query)?)
            }
            "explain" => {
                let code =
                    (message.code.as_deref()).ok_or_else(|| Error::bad("explain needs a code"))?;
                to_value(explain::explain(
                    self.service,
                    &message.target,
                    code,
                    &message.mods,
                    message.file.as_deref(),
                )?)
            }
            "patch_values" => to_value(patch::view(self.service, &message.target, &message.mods)?),
            "inspect" => {
                let path = message
                    .path
                    .as_deref()
                    .ok_or_else(|| Error::bad("inspect needs a path"))?;
                let mut progress = |step: import::Progress| self.progress(&message.id, &step);
                to_value(service.inspect(path, self.caller_of(None), &mut progress)?)
            }
            "profile_export" => {
                let path = message
                    .path
                    .as_deref()
                    .ok_or_else(|| Error::bad("profile_export needs a path"))?;
                to_value(crate::export::export_profile(
                    self.service,
                    &message.target,
                    path,
                    self.caller_of(None),
                )?)
            }
            other => Err(Error::bad(own!("{} is not a request", text::quote(other)))),
        }
    }
}

impl Session<'_> {
    /// Who sends a request with the actor `actor`, or with the connection's
    /// actor. The launcher's requests are always the player's. Any other
    /// client counts as an AI unless its actor is "You", "kjk Studio" or
    /// "Steam Workshop". It is a program and no person at a terminal, so its
    /// actor "You" cannot take the actions that only the player may take.
    fn caller_of(&self, actor: Option<&str>) -> Caller {
        if self.launcher {
            Caller::Person
        } else {
            Caller::of_actor_in(actor.unwrap_or(&self.actor), false)
        }
    }

    /// Whether an AI reads the replies. A client that says nothing about
    /// itself counts as one.
    fn reads_as_ai(&self) -> bool {
        self.caller_of(None) == Caller::Ai
    }

    /// Sends a `progress` message for the request `id`.
    fn progress(&self, id: &Value, step: &import::Progress) {
        let _ = send(
            &self.out,
            &json!({ "type": "progress", "id": id, "stage": step.stage, "done": step.done, "total": step.total }),
        );
    }
}

/// The commands of an `apply` request.
fn commands_of(values: &[Value]) -> Result<Vec<ModCommand>> {
    (values.iter())
        .map(|value| {
            serde_json::from_value(value.clone())
                .map_err(|error| Error::bad(own!("a command is not a mod command: {error}")))
        })
        .collect()
}

/// The plan ID of a `pending`, `approve` or `reject` request.
fn plan_id(message: &Message) -> Result<&str> {
    (message.plan_id.as_deref()).ok_or_else(|| Error::bad("the request needs a plan_id"))
}

/// The refusal of a request in a batch that already failed.
fn refused_batch(why: Words) -> Error {
    let failed = "The batch applies nothing, because one of its requests failed. The error was: ";
    Error::bad(Words::from(failed).then(why))
        .hint("send end if the batch is still open, then send the whole batch again")
}

pub(crate) fn to_value(value: impl serde::Serialize) -> Result<Value> {
    serde_json::to_value(value).map_err(|error| Error::bad(error.to_string()))
}

/// The `reply` message for a request's answer.
pub fn reply(id: &Value, answer: Result<Value>) -> Value {
    match answer {
        Ok(result) => json!({ "type": "reply", "id": id, "ok": true, "result": result }),
        Err(error) => {
            let mut message = json!({ "type": "reply", "id": id, "ok": false });
            if let (Value::Object(message), Ok(Value::Object(error))) =
                (&mut message, serde_json::to_value(&error))
            {
                message.extend(error);
            }
            message
        }
    }
}

/// [`reply`] for an AI when `ai` says so: text that a mod wrote is only in
/// `untrusted_metadata` ([`untrusted::for_ai`]).
pub(crate) fn reply_to(ai: bool, paths: &Paths, id: &Value, answer: Result<Value>) -> Value {
    if !ai {
        return reply(id, answer);
    }
    let mut message = match answer {
        Ok(result) => {
            json!({ "ok": true, "result": untrusted::for_ai(result, Some(paths), &[]) })
        }
        Err(error) => crate::ai_error_json(&error),
    };
    message["type"] = json!("reply");
    message["id"] = id.clone();
    message
}

/// Serves requests from `input` until it ends, or until the reader of
/// `out` goes away. `checks` runs the full check, and `version` is the kjk
/// version that the `hello` message names.
pub fn serve(
    service: &Service,
    checks: Option<SharedChecks>,
    version: &str,
    input: impl BufRead,
    out: Out,
) -> io::Result<()> {
    let rev = State::read(&service.paths).map_or(0, |state| state.rev);
    // The state is read before `hello`, so that every change after `hello`
    // sends a `state` message.
    let shown = live::state(&service.paths);
    send(
        &out,
        &json!({ "type": "hello", "protocol": PROTOCOL, "kjk": version, "rev": rev, "root": service.paths.root, "features": FEATURES }),
    )?;
    let wakes = Wakes::new();
    let stopper = wakes.stopper();
    let watcher = {
        let (paths, out) = (service.paths.clone(), out.clone());
        std::thread::spawn(move || watch_with(&paths, &out, rev, wakes, Some(shown)))
    };
    let mut session = Session {
        service,
        out: out.clone(),
        checks,
        checker: None,
        actor: crate::bus::DEFAULT_ACTOR.to_string(),
        launcher: false,
        session: store::new_id("serve-"),
        batch: None,
        failed: None,
        flag: None,
    };
    let served = (|| {
        for line in Lines(input) {
            let line = line.inspect_err(|why| {
                if let Some(says) = lines::unreadable(why) {
                    let _ = send(&out, &reply(&Value::Null, Err(Error::bad(says))));
                }
            })?;
            if line.trim().is_empty() {
                continue;
            }
            let (id, answer) = match serde_json::from_str::<Message>(&line) {
                Ok(message) if message.op == "check" => {
                    (message.id.clone(), session.check(&message).map(|()| None))
                }
                Ok(message) => (message.id.clone(), session.handle(message).map(Some)),
                Err(error) => (
                    Value::Null,
                    Err(Error::bad(own!("the line is not a request: {error}"))),
                ),
            };
            if let Some(answer) = session.settle(answer).transpose() {
                let ai = session.reads_as_ai();
                send(&out, &reply_to(ai, &service.paths, &id, answer))?;
            }
        }
        Ok(())
    })();
    // The launcher's mark goes when its input ends, also while a check runs.
    let checker = session.checker.take();
    drop(session);
    if let Some(checker) = checker.filter(|_| served.is_ok()) {
        checker.finish();
    }
    stopper.stop();
    let _ = watcher.join();
    served
}

/// The `change` message of a revision. The summary names archive files, so
/// it goes in `untrusted_metadata`.
pub fn change_message(revision: &Revision) -> Value {
    json!({
        "type": "change",
        "rev": revision.rev,
        "time": revision.time,
        "actor": untrusted::clean(&revision.actor),
        "ai": revision.ai,
        "session": revision.session,
        "plan": revision.plan,
        "approved_by": revision.approved_by,
        "profiles": revision.touched(),
        "mods": revision.touched_mods(),
        "untrusted_metadata": untrusted::metadata([("summary", revision.summary.clone().into())]),
    })
}

/// The `state` message of `state`.
pub fn state_message(state: &live::LiveState) -> Value {
    let mut message = json!({ "type": "state" });
    if let (Value::Object(message), Ok(Value::Object(fields))) =
        (&mut message, serde_json::to_value(state))
    {
        message.extend(fields);
    }
    message
}

/// Why a watcher wakes.
enum Wake {
    /// A file in the mods folder changed.
    Changed,
    /// The watcher must stop.
    Stop,
}

/// The channel that wakes a [`watch`].
pub struct Wakes {
    tx: mpsc::Sender<Wake>,
    rx: mpsc::Receiver<Wake>,
}

impl Wakes {
    pub fn new() -> Wakes {
        let (tx, rx) = mpsc::channel();
        Wakes { tx, rx }
    }

    /// Stops the watcher that reads this channel.
    pub fn stopper(&self) -> Stopper {
        Stopper(self.tx.clone())
    }
}

impl Default for Wakes {
    fn default() -> Wakes {
        Wakes::new()
    }
}

/// Stops a running [`watch`] at once.
#[derive(Clone)]
pub struct Stopper(mpsc::Sender<Wake>);

impl Stopper {
    pub fn stop(&self) {
        let _ = self.0.send(Wake::Stop);
    }
}

/// Writes a `change` message for each revision after `seen`. It wakes on the
/// file system's events in the mods folder, where `state.json` is, and at
/// least every [`POLL`]. It returns when its [`Stopper`] stops it, or when
/// the reader of `out` goes away.
pub fn watch(paths: &Paths, out: &Out, seen: u64, wakes: Wakes) {
    watch_with(paths, out, seen, wakes, None);
}

/// [`watch`], which also writes a `state` message whenever the
/// [`live::LiveState`] differs from the one it wrote last, when `shown`
/// is the state that the client already knows.
fn watch_with(
    paths: &Paths,
    out: &Out,
    mut seen: u64,
    wakes: Wakes,
    shown: Option<live::LiveState>,
) {
    let folder = paths.mods();
    let _ = std::fs::create_dir_all(&folder);
    let tx = wakes.tx.clone();
    // On Linux, notify also reports that a file was opened or closed for
    // reading. The loop below reads `state.json`, so those events would wake
    // it again at once, and it would never rest.
    let watcher = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
        if event.is_ok_and(|event| !event.kind.is_access()) {
            let _ = tx.send(Wake::Changed);
        }
    });
    let _watcher = watcher.and_then(|mut watcher| {
        use notify::Watcher;
        watcher.watch(&folder, notify::RecursiveMode::NonRecursive)?;
        Ok(watcher)
    });
    let mut failed = 0;
    let mut shown = shown;
    loop {
        // One read of the state answers every event that came before it. A
        // stop counts even when a change event follows it.
        let first = wakes.rx.recv_timeout(POLL).ok();
        let mut stop = matches!(first, Some(Wake::Stop));
        while let Ok(next) = wakes.rx.try_recv() {
            stop |= matches!(next, Wake::Stop);
        }
        if stop {
            return;
        }
        let Ok(state) = State::read(paths) else {
            continue;
        };
        if state.rev < seen {
            seen = state.rev;
        }
        // At most the newest 50 revisions are sent after a long gap.
        for rev in (seen + 1).max(state.rev.saturating_sub(49))..=state.rev {
            match Revision::read(paths, rev) {
                Ok(revision) => {
                    if send(out, &change_message(&revision)).is_err() {
                        return;
                    }
                }
                // A revision that exists but cannot be read yet is tried
                // again at the next wake. A revision whose file is gone was
                // taken back, so there is nothing to send.
                Err(_) if paths.revision(rev).exists() && failed < READ_TRIES => {
                    failed += 1;
                    break;
                }
                Err(_) => {}
            }
            failed = 0;
            seen = rev;
        }
        if let Some(shown) = shown.as_mut() {
            let now = live::state(paths);
            if now != *shown {
                if send(out, &state_message(&now)).is_err() {
                    return;
                }
                *shown = now;
            }
        }
    }
}
