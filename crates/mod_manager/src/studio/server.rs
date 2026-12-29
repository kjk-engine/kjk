//! The pipe's end in kjk Studio.
//!
//! Each program that opens the pipe has a thread of its own. The thread
//! answers the handshake itself. Everything else goes to Studio's main thread
//! as an [`Ask`], in the order in which it came, and Studio answers it when it
//! is done. A long answer sends progress messages until then.
//!
//! A connection does one of two things. It uses the tools of Studio, or a
//! second start of Studio hands over the mod that the player opened. Its first
//! request says which. A second start gets one answer, and then its connection
//! closes. A program that uses the tools loses its place after [`GREETING`],
//! unless it sent a valid `initialize`. The two kinds of connections have places
//! of their own ([`PROGRAMS`] and [`SECOND_STARTS`]).

use std::collections::BTreeMap;
use std::io::{self, BufReader, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use serde_json::{Map, Value, json};

use super::pipe::{self, Listener, NoPipe, Reader, Stream};
use crate::Result;
use crate::lines::{self, Lines};
use crate::making::Made;
use crate::mcp::{self, Fault};

/// How often a program hears that a long call goes on.
const SAYS_EVERY: Duration = Duration::from_secs(2);

/// The most programs that can use Studio's tools at once.
pub const PROGRAMS: usize = 16;

/// How many more places there are, for second starts of Studio alone.
pub const SECOND_STARTS: usize = 2;

/// How long a program may take for its `initialize`. After that, it may stay
/// quiet for hours.
pub const GREETING: Duration = Duration::from_secs(10);

/// The same for the places of the second starts. A second start sends its
/// request at once.
const SHORT_GREETING: Duration = Duration::from_secs(1);

/// The name of a second start of Studio in the Agent log. It is no AI, so the
/// list of the AIs does not have it.
pub const SECOND_START: &str = "Another start of kjk Studio";

/// What a program asks Studio for.
#[derive(Clone, Debug, PartialEq)]
pub enum Wants {
    /// One use of a tool.
    Call {
        tool: String,
        args: Map<String, Value>,
    },
    /// The mod in `folder`, which a second start of Studio hands over. A start
    /// without a mod only asks for Studio's window.
    Open { folder: Option<PathBuf> },
}

enum Event {
    Says(String),
    Done(std::result::Result<Value, Fault>),
}

/// One request that waits for Studio's answer.
#[derive(Debug)]
pub struct Ask {
    /// The name of the AI, such as "Claude Code", or [`SECOND_START`].
    pub client: String,
    pub wants: Wants,
    answers: Sender<Event>,
}

impl Ask {
    /// Tells the program how far the work is.
    pub fn says(&self, message: impl Into<String>) {
        let _ = self.answers.send(Event::Says(message.into()));
    }

    /// Answers the use of a tool. No path in the answers of Studio is outside
    /// `untrusted_metadata`, so the folders of kjk do not matter here.
    pub fn answer(&self, made: Result<Made>) {
        self.send(Ok(mcp::tool_result(made, None)));
    }

    /// Answers a second start of Studio with a sentence for the player.
    pub fn opened(&self, says: &str) {
        self.send(Ok(json!({ "says": says })));
    }

    fn send(&self, answer: std::result::Result<Value, Fault>) {
        let _ = self.answers.send(Event::Done(answer));
    }
}

type Names = Arc<Mutex<BTreeMap<u64, String>>>;

/// What Studio tells every program about itself.
struct About {
    version: String,
    tools: Vec<Value>,
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Studio's pipe while it is open. It closes when this goes away, and then
/// another Studio can open it.
pub struct Server {
    folder: PathBuf,
    place: PathBuf,
    names: Names,
    closing: Arc<AtomicBool>,
    accepts: Option<JoinHandle<()>>,
}

impl Drop for Server {
    fn drop(&mut self) {
        self.closing.store(true, Ordering::Relaxed);
        // The thread waits for the next program. This one wakes it, and then
        // the thread gives the pipe and the lock of the folder back.
        let woken = pipe::connect(&self.folder, Some(&self.place)).is_ok();
        if let Some(accepts) = self.accepts.take().filter(|_| woken) {
            let _ = accepts.join();
        }
    }
}

impl Server {
    /// Opens the pipe of the link folder `folder`. The requests come out of
    /// the receiver. `version` is the version of Studio, and `tools` is what
    /// `tools/list` answers.
    pub fn open(
        folder: &Path,
        version: &str,
        tools: Vec<Value>,
    ) -> std::result::Result<(Server, Receiver<Ask>), NoPipe> {
        let listener = Listener::open(folder)?;
        let (asks, asked) = mpsc::channel();
        let mut server = Server {
            folder: folder.to_path_buf(),
            place: listener.place().to_path_buf(),
            names: Names::default(),
            closing: Arc::default(),
            accepts: None,
        };
        let shared = Shared {
            names: server.names.clone(),
            about: Arc::new(About {
                version: version.to_string(),
                tools,
            }),
            asks,
            closing: server.closing.clone(),
        };
        let accepts = std::thread::Builder::new()
            .name("studio pipe".into())
            .spawn(move || accept_all(&listener, &shared))
            .map_err(|why| NoPipe::Failed(why.to_string()))?;
        server.accepts = Some(accepts);
        Ok((server, asked))
    }

    /// Where the pipe is.
    pub fn place(&self) -> &Path {
        &self.place
    }

    /// The names of the AIs that use the pipe now.
    pub fn clients(&self) -> Vec<String> {
        lock(&self.names).values().cloned().collect()
    }
}

/// What the threads of the pipe have together.
#[derive(Clone)]
struct Shared {
    names: Names,
    about: Arc<About>,
    asks: Sender<Ask>,
    closing: Arc<AtomicBool>,
}

/// The places of one kind of connection.
#[derive(Clone)]
struct Places {
    taken: Arc<AtomicUsize>,
    most: usize,
}

/// One of the [`Places`]. It is free again when this goes away.
struct Place(Arc<AtomicUsize>);

impl Drop for Place {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Relaxed);
    }
}

impl Places {
    fn new(most: usize) -> Places {
        Places {
            taken: Arc::default(),
            most,
        }
    }

    /// A free place, if there is one.
    fn take(&self) -> Option<Place> {
        let one_more = |taken: usize| (taken < self.most).then_some(taken + 1);
        (self.taken)
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, one_more)
            .ok()?;
        Some(Place(self.taken.clone()))
    }
}

fn accept_all(listener: &Listener, shared: &Shared) {
    let programs = Places::new(PROGRAMS);
    let second_starts = Places::new(SECOND_STARTS);
    let mut id = 0;
    loop {
        let stream = listener.accept();
        if shared.closing.load(Ordering::Relaxed) {
            return;
        }
        let Ok(stream) = stream else {
            std::thread::sleep(Duration::from_millis(100));
            continue;
        };
        // What the connection does is not known yet. It gets a place for a
        // program first, and moves when it turns out to be a second start.
        let program = programs.take();
        let spare = program.is_none();
        let Some(place) = program.or_else(|| second_starts.take()) else {
            continue;
        };
        id += 1;
        let mut talk = Talk {
            id,
            shared: shared.clone(),
            client: mcp::client_name(""),
            place,
            second_starts: second_starts.clone(),
            spare,
            uses_tools: false,
        };
        let _ = std::thread::Builder::new()
            .name("studio pipe client".into())
            .spawn(move || {
                let _ = talk.run(stream);
                lock(&talk.shared.names).remove(&id);
            });
    }
}

/// The talk with one program.
struct Talk {
    id: u64,
    shared: Shared,
    client: String,
    place: Place,
    second_starts: Places,
    /// Whether the connection got one of the places for second starts when it
    /// opened.
    spare: bool,
    /// Whether the connection sent a request of a program that uses the tools.
    uses_tools: bool,
}

impl Talk {
    /// Answers the requests of the program until the connection closes. A second
    /// start of Studio gets one answer.
    fn run(&mut self, stream: Stream) -> io::Result<()> {
        let mut out = stream.try_clone()?;
        let mut reader = Reader::new(stream, self.shared.closing.clone());
        let greeting = if self.spare { SHORT_GREETING } else { GREETING };
        reader.until = Some(Instant::now() + greeting);
        let mut lines = Lines(BufReader::new(reader));
        while let Some(line) = lines.next() {
            let line = match line {
                Ok(line) => line,
                Err(why) => {
                    if let Some(says) = lines::unreadable(&why) {
                        let answer = Err(Fault::unreadable(says));
                        send(&mut out, &mcp::response(&Value::Null, answer))?;
                    }
                    return Err(why);
                }
            };
            if line.trim().is_empty() {
                continue;
            }
            let message = match serde_json::from_str::<Value>(&line) {
                Ok(message) => message,
                Err(why) => {
                    let answer = Err(Fault::not_json(&why));
                    send(&mut out, &mcp::response(&Value::Null, answer))?;
                    continue;
                }
            };
            // A notification needs no answer.
            let Some(id) = message.get("id") else {
                continue;
            };
            let method = message.get("method").and_then(Value::as_str);
            let second_start = method == Some(super::OPEN);
            let answer = match self.takes(second_start) {
                Ok(()) => self.request(&message, &mut out)?,
                Err(why) => Err(why),
            };
            if method == Some("initialize") && answer.is_ok() {
                lines.0.get_mut().until = None;
            }
            send(&mut out, &mcp::response(id, answer))?;
            if second_start && !self.uses_tools {
                return Ok(());
            }
        }
        Ok(())
    }

    /// Whether this connection takes a request of a program that uses the tools,
    /// or the request of a second start.
    fn takes(&mut self, second_start: bool) -> std::result::Result<(), Fault> {
        match (second_start, self.spare, self.uses_tools) {
            (true, _, true) => Err(Fault::not_here(
                "A program that uses the tools of kjk Studio cannot hand over a mod.",
            )),
            (true, false, false) => {
                // Without a free place for second starts, the connection stays
                // where it is until it has its answer.
                if let Some(place) = self.second_starts.take() {
                    self.place = place;
                }
                Ok(())
            }
            (true, true, false) => Ok(()),
            (false, true, _) => Err(Fault::not_here(&format!(
                "{PROGRAMS} programs are already connected to kjk Studio. Close one of them first."
            ))),
            (false, false, _) => {
                self.uses_tools = true;
                Ok(())
            }
        }
    }

    /// Notes the name that the program has in `client`, the `clientInfo` of
    /// MCP.
    fn met(&mut self, client: Option<&Value>) {
        let name = client.and_then(|client| client.get("name")?.as_str());
        if let Some(name) = name {
            self.client = mcp::client_name(name);
            lock(&self.shared.names).insert(self.id, self.client.clone());
        }
    }

    fn request(
        &mut self,
        message: &Value,
        out: &mut Stream,
    ) -> io::Result<std::result::Result<Value, Fault>> {
        let empty = json!({});
        let params = message.get("params").unwrap_or(&empty);
        if self.uses_tools {
            self.met(params.get("clientInfo"));
            self.met(params.pointer(mcp::META_CLIENT_POINTER));
        } else {
            self.client = SECOND_START.to_string();
        }
        let text = |name: &str| params.get(name).and_then(Value::as_str);
        let wants = match message.get("method").and_then(Value::as_str) {
            Some("initialize") => {
                let Some(version) = text("protocolVersion") else {
                    return Ok(Err(Fault::bad_greeting()));
                };
                return Ok(Ok(json!({
                    "protocolVersion": mcp::version_for(Some(version)),
                    "capabilities": { "tools": {} },
                    "serverInfo": {
                        "name": "kjk-studio",
                        "title": "kjk Studio",
                        "version": self.shared.about.version,
                    },
                })));
            }
            Some("ping") => return Ok(Ok(json!({}))),
            Some("tools/list") => return Ok(Ok(json!({ "tools": self.shared.about.tools }))),
            Some("tools/call") => match (text("name"), params.get("arguments")) {
                (Some(tool), None | Some(Value::Null)) => Wants::Call {
                    tool: tool.to_string(),
                    args: Map::new(),
                },
                (Some(tool), Some(Value::Object(args))) => Wants::Call {
                    tool: tool.to_string(),
                    args: args.clone(),
                },
                _ => return Ok(Err(Fault::bad_call())),
            },
            Some(super::OPEN) => Wants::Open {
                folder: text("folder").map(PathBuf::from),
            },
            other => return Ok(Err(Fault::no_method(other.unwrap_or("")))),
        };
        let token = mcp::progress_token(params);
        self.ask(wants, token.as_ref(), out)
    }

    /// Hands `wants` to Studio's main thread and waits for the answer.
    fn ask(
        &self,
        wants: Wants,
        token: Option<&Value>,
        out: &mut Stream,
    ) -> io::Result<std::result::Result<Value, Fault>> {
        let (answers, events) = mpsc::channel();
        let ask = Ask {
            client: self.client.clone(),
            wants,
            answers,
        };
        // Without Studio's main thread there is no answer. The pipe closes, as
        // it does when Studio crashes, and the program sees that Studio is gone.
        let gone = || io::Error::from(io::ErrorKind::BrokenPipe);
        self.shared.asks.send(ask).map_err(|_| gone())?;
        let began = Instant::now();
        let mut sent = 0_u64;
        loop {
            let message = match events.recv_timeout(SAYS_EVERY) {
                Ok(Event::Done(answer)) => return Ok(answer),
                Ok(Event::Says(message)) => message,
                Err(RecvTimeoutError::Timeout) => format!(
                    "kjk Studio is working on it ({} seconds so far)",
                    began.elapsed().as_secs()
                ),
                Err(RecvTimeoutError::Disconnected) => return Err(gone()),
            };
            if let Some(token) = token {
                sent += 1;
                send(out, &mcp::progress(token, sent, &message))?;
            }
        }
    }
}

/// Writes `message` as one line.
fn send(out: &mut Stream, message: &Value) -> io::Result<()> {
    out.write_all(format!("{message}\n").as_bytes())
}
