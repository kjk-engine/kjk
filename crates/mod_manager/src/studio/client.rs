//! The pipe's end in a program that asks kjk Studio for something.

use std::io::{self, BufReader, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::pipe::{self, Reader, Stream};
use crate::lines::Lines;
use crate::mcp;

/// How long Studio may take for an answer that its pipe gives itself, such as
/// the list of the tools.
const ANSWER: Duration = Duration::from_secs(10);

/// How long Studio may be quiet while it works on a request. It says every two
/// seconds how far it is, so a Studio that says nothing for this long hangs.
const QUIET: Duration = Duration::from_secs(30);

/// Why a request has no result.
#[derive(Debug)]
pub enum Lost {
    /// Studio closed, or it crashed, or it does not answer any more. This
    /// connection is of no more use.
    Closed,
    /// Studio refused the request with this message.
    Refused(String),
}

/// An open pipe to a running kjk Studio.
pub struct Connection {
    lines: Lines<BufReader<Reader>>,
    out: Stream,
    next: u64,
}

impl Connection {
    /// Opens the pipe of the Studio that uses the link folder `folder`, and
    /// says that the program is `client`. It is `None` when no Studio with
    /// that folder runs.
    pub fn open(folder: &Path, client: &str) -> Option<Connection> {
        let mut connection = Connection::to(folder)?;
        let hello = json!({
            "protocolVersion": mcp::version_for(None),
            "capabilities": {},
            "clientInfo": { "name": client, "version": "" },
        });
        connection.ask("initialize", hello, &mut |_| {}).ok()?;
        Some(connection)
    }

    /// The open pipe of the Studio that uses the link folder `folder`, before
    /// the first request.
    fn to(folder: &Path) -> Option<Connection> {
        let out = pipe::connect(folder, named(folder).as_deref()).ok()?;
        let reader = Reader::new(out.try_clone().ok()?, Arc::default());
        Some(Connection {
            lines: Lines(BufReader::new(reader)),
            out,
            next: 0,
        })
    }

    /// Sends the request `method` and waits for its result. `says` gets the
    /// progress messages. A Studio that closes in the meantime ends the wait
    /// at once, and so does one that hangs, after [`QUIET`].
    pub fn ask(
        &mut self,
        method: &str,
        mut params: Value,
        says: &mut dyn FnMut(&str),
    ) -> Result<Value, Lost> {
        self.next += 1;
        let id = self.next;
        // These go to Studio's main thread, which can work for a long time.
        let works = ["tools/call", super::OPEN].contains(&method);
        if works {
            params["_meta"]["progressToken"] = json!(id);
        }
        let began = Instant::now();
        let request = json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params });
        let closed = |_: io::Error| Lost::Closed;
        (self.out.write_all(format!("{request}\n").as_bytes())).map_err(closed)?;
        loop {
            self.lines.0.get_mut().until = Some(if works {
                Instant::now() + QUIET
            } else {
                began + ANSWER
            });
            let line = self.lines.next().ok_or(Lost::Closed)?.map_err(closed)?;
            let message: Value = serde_json::from_str(&line).map_err(|_| Lost::Closed)?;
            if message.get("id").and_then(Value::as_u64) != Some(id) {
                if let Some(text) = message.pointer("/params/message").and_then(Value::as_str) {
                    says(text);
                }
                continue;
            }
            if let Some(result) = message.get("result") {
                return Ok(result.clone());
            }
            let why = message.pointer("/error/message").and_then(Value::as_str);
            return Err(Lost::Refused(why.unwrap_or("").to_string()));
        }
    }
}

/// Hands a second start of Studio to the one that uses the link folder
/// `link`, with the mod in `folder` when the player opened one. The answer is a
/// sentence of that Studio for the player. A Studio that loads a project
/// answers after that. Without an answer, that Studio is gone, or its pipe is
/// not open yet.
pub fn hand_over(link: &Path, folder: Option<&Path>) -> Option<String> {
    let asked = match folder {
        Some(folder) => json!({ "folder": folder }),
        None => json!({}),
    };
    let answer = Connection::to(link)?.ask(super::OPEN, asked, &mut |_| {});
    Some(answer.ok()?["says"].as_str().unwrap_or("").to_string())
}

/// Where Studio says in `live.json` that its pipe is.
fn named(folder: &Path) -> Option<PathBuf> {
    let text = std::fs::read_to_string(folder.join("live.json")).ok()?;
    let live: Value = serde_json::from_str(&text).ok()?;
    live.get("mcp_socket")?.as_str().map(PathBuf::from)
}
