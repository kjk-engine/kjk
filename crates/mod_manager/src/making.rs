//! The tools of `kjk mod mcp` with which an AI makes a mod: `guide`, `find`,
//! `new`, `check`, `preview`, `try`, `build` and `pack`.
//!
//! These tools need the game's own code, which this crate does not have. So
//! this crate has their names, their arguments and the rules about who may
//! use them, and the `kjk` program passes a [`Maker`] that does the work.

use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

use serde_json::{Map, Value, json};

use crate::access::Access;
use crate::bus::Service;
use crate::{Error, ErrorCode, Paths, Result, untrusted};

/// How often the AI hears that long work goes on.
const SAYS_EVERY: Duration = Duration::from_secs(2);

/// The stack of the thread that does the work, in bytes. It is as large as
/// the main thread's on macOS and Linux, because the work runs the game's own
/// code.
const STACK: usize = 8 << 20;

/// The most bytes that the pictures of one answer have. Some clients refuse
/// an answer of more than 1 MB, and base64 makes the pictures a third larger.
pub const PICTURE_BYTES: usize = 640 * 1024;

/// What a tool does with a mod.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Making {
    Guide,
    Find,
    New,
    Check,
    Preview,
    Try,
    Build,
    Pack,
}

impl Making {
    /// Whether the tool only reads the game, the guides and the files of a mod.
    /// `check` also puts converted files in kjk's store, which is a cache. An
    /// AI that may only read can use no other tool.
    pub fn only_reads(self) -> bool {
        matches!(self, Making::Guide | Making::Find | Making::Check)
    }

    /// What kjk does, for the progress messages.
    fn doing(self) -> &'static str {
        match self {
            Making::Guide => "kjk reads the guide",
            Making::Find => "kjk looks in the game",
            Making::New => "kjk makes the mod",
            Making::Check => "kjk checks the mod",
            Making::Preview => "kjk draws the mod",
            Making::Try => "kjk tries the mod in the game",
            Making::Build => "kjk builds the mod",
            Making::Pack => "kjk packs the mod",
        }
    }
}

/// One use of a tool.
#[derive(Clone, Copy, Debug)]
pub struct Call<'a> {
    pub making: Making,
    /// The tool's arguments. Their names and types are checked.
    pub args: &'a Map<String, Value>,
    /// The name of the AI.
    pub actor: &'a str,
    /// The AI's session.
    pub session: &'a str,
}

/// A picture for the AI, small enough for its client.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Image {
    /// What the picture shows.
    pub shows: String,
    /// The type of `bytes`, such as `image/jpeg`.
    pub mime: &'static str,
    pub bytes: Vec<u8>,
}

/// What a tool made.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Made {
    pub answer: Value,
    pub pictures: Vec<Image>,
    /// The fields of the answer with text that no mod wrote, such as the text
    /// of a guide ([`untrusted::for_ai`]).
    pub kept: &'static [&'static str],
}

impl Made {
    /// The same, with the text of mods only in `untrusted_metadata`.
    pub(crate) fn for_ai(mut self, paths: Option<&Paths>) -> Made {
        self.answer = untrusted::for_ai(self.answer, paths, self.kept);
        self
    }
}

/// The program that has the guides, finds names in the game, and makes, checks, draws, tries, builds and packs mods.
pub trait Maker: Sync {
    fn make(&self, service: &Service, call: &Call) -> Result<Made>;
}

/// Does the work of `call` on another thread, and calls `says` with a
/// sentence every two seconds until the work ends.
pub(crate) fn run(
    maker: &dyn Maker,
    service: &Service,
    call: &Call,
    says: &mut dyn FnMut(String),
) -> Result<Made> {
    if !call.making.only_reads() {
        Access::read(&service.paths)?.allows_ai_changes()?;
    }
    let began = Instant::now();
    std::thread::scope(|scope| {
        let (done, answers) = mpsc::channel();
        std::thread::Builder::new()
            .name("making a mod".into())
            .stack_size(STACK)
            .spawn_scoped(scope, move || {
                let made = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    maker.make(service, call)
                }));
                let _ = done.send(made);
            })
            .map_err(|error| Error::io("the thread that makes the mod", error))?;
        loop {
            match answers.recv_timeout(SAYS_EVERY) {
                Ok(Ok(made)) => return made,
                Err(RecvTimeoutError::Timeout) => says(format!(
                    "{} ({} seconds so far)",
                    call.making.doing(),
                    began.elapsed().as_secs()
                )),
                Ok(Err(_)) | Err(RecvTimeoutError::Disconnected) => {
                    return Err(Error::new(
                        ErrorCode::Io,
                        "The work stopped because of an error in kjk.",
                    ));
                }
            }
        }
    })
}

/// The pictures as MCP content: a line with what each one shows, and the
/// picture itself.
pub(crate) fn content(pictures: &[Image]) -> impl Iterator<Item = Value> + '_ {
    pictures.iter().enumerate().flat_map(|(nth, picture)| {
        let shows = untrusted::clean(&picture.shows);
        [
            json!({ "type": "text", "text": format!("Picture {}: {shows}", nth + 1) }),
            json!({ "type": "image", "data": base64(&picture.bytes), "mimeType": picture.mime }),
        ]
    })
}

/// `bytes` as base64 (RFC 4648, section 4), the form of pictures in MCP.
fn base64(bytes: &[u8]) -> String {
    const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut text = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for three in bytes.chunks(3) {
        let at = |n: usize| u32::from(three.get(n).copied().unwrap_or(0));
        let bits = at(0) << 16 | at(1) << 8 | at(2);
        for n in 0..4 {
            let letter = LETTERS[(bits >> (18 - 6 * n) & 63) as usize];
            // One byte has two letters, and two bytes have three.
            let filled = n <= three.len();
            text.push(if filled { char::from(letter) } else { '=' });
        }
    }
    text
}
