//! The pipe's end in a program that asks kjk Studio for something.

use std::io::{self, BufRead, BufReader, Write};
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use super::pipe::{self, Stream};
use crate::mcp;

/// Why a request has no result.
#[derive(Debug)]
pub enum Lost {
    /// Studio closed, or it crashed.
    Closed,
    /// Studio refused the request with this message.
    Refused(String),
}

/// An open pipe to a running kjk Studio.
pub struct Connection {
    reader: BufReader<Stream>,
    out: Stream,
    next: u64,
}

impl Connection {
    /// Opens the pipe of the Studio that uses the link folder `folder`, and
    /// says that the program is `client`. It is `None` when no Studio with
    /// that folder runs.
    pub fn open(folder: &Path, client: &str) -> Option<Connection> {
        let out = pipe::connect(folder, named(folder).as_deref()).ok()?;
        let mut connection = Connection {
            reader: BufReader::new(out.try_clone().ok()?),
            out,
            next: 0,
        };
        let hello = json!({
            "protocolVersion": mcp::version_for(None),
            "capabilities": {},
            "clientInfo": { "name": client, "version": "" },
        });
        connection.ask("initialize", hello, &mut |_| {}).ok()?;
        Some(connection)
    }

    /// Sends the request `method` and waits for its result. `says` gets the
    /// progress messages. A Studio that closes in the meantime ends the wait
    /// at once.
    pub fn ask(
        &mut self,
        method: &str,
        params: Value,
        says: &mut dyn FnMut(&str),
    ) -> Result<Value, Lost> {
        self.next += 1;
        let id = self.next;
        let request = json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params });
        let closed = |_: io::Error| Lost::Closed;
        (self.out.write_all(format!("{request}\n").as_bytes())).map_err(closed)?;
        loop {
            let mut line = String::new();
            if self.reader.read_line(&mut line).map_err(closed)? == 0 {
                return Err(Lost::Closed);
            }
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

/// Where Studio says in `live.json` that its pipe is.
fn named(folder: &Path) -> Option<PathBuf> {
    let text = std::fs::read_to_string(folder.join("live.json")).ok()?;
    let live: Value = serde_json::from_str(&text).ok()?;
    live.get("mcp_socket")?.as_str().map(PathBuf::from)
}
