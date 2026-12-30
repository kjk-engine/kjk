//! How long `kjk mod check` takes, and what a person sees while it runs.

use std::io::IsTerminal as _;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use vfs::check_time::CheckTime;

/// The seconds in which an AI gets the answer of a check. Many AI programs
/// wait no longer for an answer.
pub const AI_CHECK_SECONDS: u64 = 60;

/// The part of [`AI_CHECK_SECONDS`] in which kjk begins no new file. It
/// finishes the files that it has begun, and writes the answer.
const LAST_SECONDS: u64 = 10;

/// How often a person sees how far the check is.
const SAID_EVERY: Duration = Duration::from_millis(500);

/// The time of a check. The check of an AI ends after [`AI_CHECK_SECONDS`].
/// The check of a person goes on to the end, and a line in the terminal shows
/// how far it is.
pub fn check_time(ai: bool) -> CheckTime {
    if ai {
        return CheckTime::at_most(Duration::from_secs(AI_CHECK_SECONDS - LAST_SECONDS));
    }
    if !std::io::stderr().is_terminal() {
        return CheckTime::default();
    }
    let said: Mutex<(Instant, bool)> = Mutex::new((Instant::now(), false));
    CheckTime::telling(move |done, all, what| {
        let mut said = said.lock().unwrap_or_else(PoisonError::into_inner);
        let (last, shown) = *said;
        if done == all {
            // The report of the check takes the place of the line.
            if shown {
                eprint!("\r\x1b[K");
            }
            *said = (Instant::now(), false);
        } else if last.elapsed() >= SAID_EVERY {
            eprint!("\r\x1b[KThe check has looked at {done} of {all} {what}.");
            *said = (Instant::now(), true);
        }
    })
}
