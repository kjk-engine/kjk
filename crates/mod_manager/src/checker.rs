//! The full checks of `kjk mod serve`.
//!
//! A full check reads the game install, which can take many seconds. It runs
//! on a thread of its own, so that the service answers other requests while
//! it runs. The checks of one connection run one after another.
//!
//! A client can ask for a check while an earlier one of the same profile
//! runs. The second request then gets the result of the first check, unless
//! the profile changed after that check read it. In that case kjk checks the
//! profile once more.

use std::collections::BTreeMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, mpsc};
use std::thread::JoinHandle;
use std::time::Instant;

use serde_json::Value;

use crate::scan::{self, Checks};
use crate::serve::{Out, reply_to, send, to_value};
use crate::{Error, ErrorCode, Paths, Result, query, store};

/// The full check, which another thread can run.
pub type SharedChecks = Arc<dyn Checks + Send + Sync>;

/// The stack of the thread, in bytes. It is as large as the main thread's
/// on macOS and Linux, because the check runs the game's own code.
const STACK: usize = 8 << 20;

/// One request for a full check.
struct Asked {
    /// The request's ID, which its reply names.
    id: Value,
    slug: String,
    /// Whether an AI reads the reply.
    ai: bool,
    at: Instant,
}

/// The thread that runs the full checks of one connection.
pub(crate) struct Checker {
    requests: mpsc::Sender<Asked>,
    thread: JoinHandle<()>,
}

impl Checker {
    /// Starts the thread. It writes the reply of each request to `out`.
    pub(crate) fn start(paths: &Paths, checks: SharedChecks, out: Out) -> Result<Checker> {
        let (requests, asked) = mpsc::channel();
        let paths = paths.clone();
        let thread = std::thread::Builder::new()
            .name("full check".into())
            .stack_size(STACK)
            .spawn(move || answer_all(&paths, &*checks, &out, asked))
            .map_err(|error| Error::io("the thread of the full check", error))?;
        Ok(Checker { requests, thread })
    }

    /// Asks for a full check of the profile `slug` for the request `id`.
    pub(crate) fn ask(&self, id: Value, slug: String, ai: bool) {
        // The thread ends early only when the reader went away, and then
        // nobody waits for the answer.
        let _ = self.requests.send(Asked {
            id,
            slug,
            ai,
            at: Instant::now(),
        });
    }

    /// Waits until every request has its reply.
    pub(crate) fn finish(self) {
        drop(self.requests);
        let _ = self.thread.join();
    }
}

/// The newest check of a profile on this thread.
struct Done {
    ended: Instant,
    /// The profile that the check read, and the state of Jedi Academy.
    basis: scan::Basis,
}

fn answer_all(paths: &Paths, checks: &dyn Checks, out: &Out, asked: mpsc::Receiver<Asked>) {
    let mut done = BTreeMap::new();
    for request in asked {
        let answer = answer(paths, checks, &mut done, &request);
        let reply = reply_to(request.ai, paths, &request.id, answer);
        if send(out, &reply).is_err() {
            return;
        }
    }
}

/// The profile's health after a full check that began after the request, or
/// that read the profile as it is now.
fn answer(
    paths: &Paths,
    checks: &dyn Checks,
    done: &mut BTreeMap<String, Done>,
    request: &Asked,
) -> Result<Value> {
    let slug = &request.slug;
    let now = scan::Basis::of(paths, &store::read_profile(paths, slug)?);
    let checked = (done.get(slug)).is_some_and(|done| request.at < done.ended && done.basis == now);
    if !checked {
        let basis = catch_unwind(AssertUnwindSafe(|| query::full_check(paths, slug, checks)))
            .unwrap_or_else(|_| {
                Err(Error::new(
                    ErrorCode::Io,
                    "The full check stopped because of an error in kjk.",
                ))
            })?;
        let ended = Instant::now();
        done.insert(slug.clone(), Done { ended, basis });
    }
    to_value(query::checked(paths, slug)?)
}
