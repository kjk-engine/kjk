//! The pipe's end in kjk Studio.
//!
//! Each program that opens the pipe has a thread of its own. The thread
//! answers the handshake itself. Everything else goes to Studio's main thread
//! as an [`Ask`], in the order in which it came, and Studio answers it when it
//! is done. A long answer sends progress messages until then.

use std::collections::BTreeMap;
use std::io::{self, BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use serde_json::{Map, Value, json};

use super::pipe::{Listener, NoPipe, Stream};
use crate::Result;
use crate::making::Made;
use crate::mcp::{self, Fault};

/// How often a program hears that a long call goes on.
const SAYS_EVERY: Duration = Duration::from_secs(2);

/// The most programs that can use the pipe at once.
const PROGRAMS: usize = 16;

/// What a program asks Studio for.
#[derive(Clone, Debug, PartialEq)]
pub enum Wants {
    /// One use of a tool.
    Call {
        tool: String,
        args: Map<String, Value>,
    },
    /// The mod in `folder`, which a second start of Studio hands over.
    Open { folder: PathBuf },
}

enum Event {
    Says(String),
    Done(std::result::Result<Value, Fault>),
}

/// One request that waits for Studio's answer.
#[derive(Debug)]
pub struct Ask {
    /// The name of the AI, such as "Claude Code".
    pub client: String,
    pub wants: Wants,
    answers: Sender<Event>,
}

impl Ask {
    /// Tells the program how far the work is.
    pub fn says(&self, message: impl Into<String>) {
        let _ = self.answers.send(Event::Says(message.into()));
    }

    /// Answers the use of a tool.
    pub fn answer(&self, made: Result<Made>) {
        self.send(Ok(mcp::tool_result(made)));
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

/// Studio's pipe while it is open.
pub struct Server {
    place: PathBuf,
    names: Names,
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
        let server = Server {
            place: listener.place().to_path_buf(),
            names: Names::default(),
        };
        let names = server.names.clone();
        let about = Arc::new(About {
            version: version.to_string(),
            tools,
        });
        std::thread::Builder::new()
            .name("studio pipe".into())
            .spawn(move || accept_all(&listener, &names, &about, &asks))
            .map_err(|why| NoPipe::Failed(why.to_string()))?;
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

fn accept_all(listener: &Listener, names: &Names, about: &Arc<About>, asks: &Sender<Ask>) {
    let taken = Arc::new(());
    let mut id = 0;
    loop {
        let stream = match listener.accept() {
            Ok(stream) => stream,
            Err(_) => {
                std::thread::sleep(Duration::from_millis(100));
                continue;
            }
        };
        if Arc::strong_count(&taken) > PROGRAMS {
            continue;
        }
        id += 1;
        let place = taken.clone();
        let (names, about, asks) = (names.clone(), about.clone(), asks.clone());
        let _ = std::thread::Builder::new()
            .name("studio pipe client".into())
            .spawn(move || {
                let _place = place;
                let _ = Talk::new(id, &names, &about, &asks).run(stream);
                lock(&names).remove(&id);
            });
    }
}

/// The talk with one program.
struct Talk<'a> {
    id: u64,
    names: &'a Names,
    about: &'a About,
    asks: &'a Sender<Ask>,
    client: String,
}

impl<'a> Talk<'a> {
    fn new(id: u64, names: &'a Names, about: &'a About, asks: &'a Sender<Ask>) -> Talk<'a> {
        Talk {
            id,
            names,
            about,
            asks,
            client: mcp::client_name(""),
        }
    }

    fn run(&mut self, stream: Stream) -> io::Result<()> {
        let mut out = stream.try_clone()?;
        for line in BufReader::new(stream).lines() {
            let line = line?;
            if line.trim().is_empty() {
                continue;
            }
            let (id, answer) = match serde_json::from_str::<Value>(&line) {
                Ok(message) => {
                    // A notification needs no answer.
                    let Some(id) = message.get("id").cloned() else {
                        continue;
                    };
                    (id, self.request(&message, &mut out)?)
                }
                Err(why) => (Value::Null, Err(Fault::not_json(&why))),
            };
            send(&mut out, &mcp::response(&id, answer))?;
        }
        Ok(())
    }

    /// Notes the name that the program has in `client`, the `clientInfo` of
    /// MCP.
    fn met(&mut self, client: Option<&Value>) {
        let name = client.and_then(|client| client.get("name")?.as_str());
        if let Some(name) = name {
            self.client = mcp::client_name(name);
            lock(self.names).insert(self.id, self.client.clone());
        }
    }

    fn request(
        &mut self,
        message: &Value,
        out: &mut Stream,
    ) -> io::Result<std::result::Result<Value, Fault>> {
        let empty = json!({});
        let params = message.get("params").unwrap_or(&empty);
        self.met(params.get("clientInfo"));
        self.met(params.pointer(mcp::META_CLIENT_POINTER));
        let text = |name: &str| params.get(name).and_then(Value::as_str);
        let wants = match message.get("method").and_then(Value::as_str) {
            Some("initialize") => {
                return Ok(Ok(json!({
                    "protocolVersion": mcp::version_for(text("protocolVersion")),
                    "capabilities": { "tools": {} },
                    "serverInfo": {
                        "name": "kjk-studio",
                        "title": "kjk Studio",
                        "version": self.about.version,
                    },
                })));
            }
            Some("ping") => return Ok(Ok(json!({}))),
            Some("tools/list") => return Ok(Ok(json!({ "tools": self.about.tools }))),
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
            Some(super::OPEN) => match text("folder") {
                Some(folder) => Wants::Open {
                    folder: PathBuf::from(folder),
                },
                None => return Ok(Err(Fault::bad_call())),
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
        self.asks.send(ask).map_err(|_| gone())?;
        let began = Instant::now();
        let mut sent = 0_u64;
        loop {
            let message = match events.recv_timeout(SAYS_EVERY) {
                Ok(Event::Done(answer)) => return Ok(answer),
                Ok(Event::Says(message)) => message,
                Err(RecvTimeoutError::Timeout) => format!(
                    "kjk Studio works on it ({} seconds so far)",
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
