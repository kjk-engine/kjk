//! `kjk mod serve` and `kjk mod watch` (plan sections 5.3 and 5.5).
//!
//! `serve` speaks JSON, one message per line. It first writes a `hello`
//! message with the protocol version. Then it answers each request line with
//! a `reply` message that has the request's `id`. Long work sends `progress`
//! messages first. Whenever any program changes the mods, it writes a
//! `change` message within 250 milliseconds.
//!
//! A request is an object with `op` and an optional `id`:
//! - `hello` with `client` and `actor`. The launcher sends
//!   `"client": "launcher"`, and its requests count as a person's.
//! - `apply` with `commands` (the JSON of [`ModCommand`]s), and optionally
//!   `profile`, `game`, `actor`, `expect_rev` and `dry_run`.
//! - `run` with `line`, one text command such as `enable tslrcm`, and the
//!   same optional keys as `apply`.
//! - `begin` and `end`. The commands of the `apply` and `run` requests
//!   between them apply as one revision at `end`.
//! - `status`, `list`, `library` (`unused`), `profiles`, `history`
//!   (`count`), `issues` and `inspect` (`path`).

use std::io::{self, BufRead, Write};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::Deserialize;
use serde_json::{Value, json};

use crate::bus::{ModCommand, Request, Service, Target};
use crate::import::{self, Limits};
use crate::store::{Revision, State};
use crate::{Error, Paths, Result, query, text};

/// The version of the protocol. A client that does not know it shows a
/// short message instead of the manager.
pub const PROTOCOL: u32 = 1;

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
fn send(out: &Out, message: &Value) -> io::Result<()> {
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
    #[serde(default)]
    commands: Vec<ModCommand>,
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
}

/// One client's session.
struct Session<'a> {
    service: &'a Service,
    out: Out,
    actor: String,
    person: bool,
    /// The request that `begin` started, while it collects commands.
    batch: Option<Request>,
}

/// Sets `into` to `from`. Two different values are refused, because the
/// requests of one batch apply as one revision.
fn merge<T: PartialEq + Clone>(into: &mut Option<T>, from: &Option<T>, what: &str) -> Result<()> {
    match (into.as_ref(), from) {
        (_, None) => Ok(()),
        (Some(old), Some(new)) if old != new => Err(Error::bad(format!(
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
    fn apply(&mut self, message: &Message, commands: Vec<ModCommand>) -> Result<Value> {
        if let Some(batch) = &mut self.batch {
            Session::add(batch, message, commands)?;
            return Ok(json!({ "queued": batch.commands.len() }));
        }
        let mut request = Request {
            person: self.person,
            ..Request::default()
        };
        Session::add(&mut request, message, commands)?;
        self.run(&message.id, request)
    }

    fn run(&self, id: &Value, mut request: Request) -> Result<Value> {
        request.actor.get_or_insert_with(|| self.actor.clone());
        let mut progress = |step: import::Progress| {
            let _ = send(
                &self.out,
                &json!({ "type": "progress", "id": id, "stage": step.stage, "done": step.done, "total": step.total }),
            );
        };
        to_value(self.service.apply(&request, &mut progress)?)
    }

    fn handle(&mut self, message: Message) -> Result<Value> {
        let service = self.service;
        let paths = &service.paths;
        match message.op.as_str() {
            "hello" => {
                if let Some(actor) = &message.actor {
                    self.actor = actor.clone();
                }
                self.person = message.client.as_deref() == Some("launcher");
                Ok(json!({ "protocol": PROTOCOL, "person": self.person }))
            }
            "apply" => self.apply(&message, message.commands.clone()),
            "run" => {
                let line = message
                    .line
                    .as_deref()
                    .ok_or_else(|| Error::bad("run needs a line"))?;
                let command = text::parse(line)?;
                self.apply(&message, vec![command])
            }
            "begin" => {
                if self.batch.is_some() {
                    return Err(Error::bad("a batch is already open"));
                }
                let mut batch = Request {
                    person: self.person,
                    ..Request::default()
                };
                Session::add(&mut batch, &message, Vec::new())?;
                self.batch = Some(batch);
                Ok(json!({ "batch": true }))
            }
            "end" => {
                let mut batch = self
                    .batch
                    .take()
                    .ok_or_else(|| Error::bad("no batch is open"))?;
                Session::add(&mut batch, &message, Vec::new())?;
                self.run(&message.id, batch)
            }
            "status" => to_value(query::status(paths)?),
            "list" => to_value(query::list(self.service, &message.target)?),
            "library" => to_value(query::library(paths, message.unused)?),
            "profiles" => to_value(query::profiles(paths)?),
            "history" => to_value(query::history(paths, message.count.unwrap_or(20))?),
            "issues" => to_value(query::list(self.service, &message.target)?.issues),
            "inspect" => {
                let path = message
                    .path
                    .as_deref()
                    .ok_or_else(|| Error::bad("inspect needs a path"))?;
                let mut progress = |step: import::Progress| {
                    let _ = send(
                        &self.out,
                        &json!({ "type": "progress", "id": message.id, "stage": step.stage, "done": step.done, "total": step.total }),
                    );
                };
                to_value(import::inspect(
                    paths,
                    path,
                    Limits::default(),
                    &mut progress,
                )?)
            }
            other => Err(Error::bad(format!(
                "{} is not a request",
                text::quote(other)
            ))),
        }
    }
}

fn to_value(value: impl serde::Serialize) -> Result<Value> {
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

/// Serves requests from `input` until it ends, or until the reader of
/// `out` goes away. `version` is the kjk version that the `hello` message
/// names.
pub fn serve(service: &Service, version: &str, input: impl BufRead, out: Out) -> io::Result<()> {
    let rev = State::read(&service.paths).map_or(0, |state| state.rev);
    send(
        &out,
        &json!({ "type": "hello", "protocol": PROTOCOL, "kjk": version, "rev": rev, "root": service.paths.root }),
    )?;
    let wakes = Wakes::new();
    let stopper = wakes.stopper();
    let watcher = {
        let (paths, out) = (service.paths.clone(), out.clone());
        std::thread::spawn(move || watch(&paths, &out, rev, wakes))
    };
    let mut session = Session {
        service,
        out: out.clone(),
        actor: crate::bus::DEFAULT_ACTOR.to_string(),
        person: false,
        batch: None,
    };
    let served = (|| {
        for line in input.lines() {
            let line = line?;
            if line.trim().is_empty() {
                continue;
            }
            let answer = match serde_json::from_str::<Message>(&line) {
                Ok(message) => {
                    let id = message.id.clone();
                    reply(&id, session.handle(message))
                }
                Err(error) => reply(
                    &Value::Null,
                    Err(Error::bad(format!("the line is not a request: {error}"))),
                ),
            };
            send(&out, &answer)?;
        }
        Ok(())
    })();
    stopper.stop();
    let _ = watcher.join();
    served
}

/// The `change` message of a revision.
pub fn change_message(revision: &Revision) -> Value {
    json!({
        "type": "change",
        "rev": revision.rev,
        "time": revision.time,
        "actor": revision.actor,
        "summary": revision.summary,
        "profiles": revision.profiles.keys().collect::<Vec<_>>(),
    })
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
pub fn watch(paths: &Paths, out: &Out, mut seen: u64, wakes: Wakes) {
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
    }
}
