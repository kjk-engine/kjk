//! The time that a check of a mod has.
//!
//! `kjk mod check` can take many minutes, because a mod can have thousands of
//! large pictures and scripts. An AI gets an answer after a fixed time, with
//! the files that kjk did not look at. A person waits, and sees how far the
//! check is.
//!
//! The check goes through many functions of several crates. So the time is a
//! property of the thread that checks, and the two loops that can take long
//! ask for it: the conversion of models and pictures, and the scripts. The game
//! sets no time, so it always loads the whole mod.

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

/// Hears how many files of how many are done, and what they are.
type Says = Box<dyn Fn(usize, usize, &str) + Send + Sync>;

/// The time of one check. Its copies are the same time.
#[derive(Clone, Default)]
pub struct CheckTime(Option<Arc<Limits>>);

#[derive(Default)]
struct Limits {
    until: Option<Instant>,
    says: Option<Says>,
    /// The files that the check did not look at.
    left: Mutex<BTreeSet<String>>,
}

thread_local! {
    static NOW: RefCell<CheckTime> = RefCell::default();
}

impl CheckTime {
    /// A check that stops after `time`.
    pub fn at_most(time: Duration) -> CheckTime {
        CheckTime(Some(Arc::new(Limits {
            until: Instant::now().checked_add(time),
            ..Limits::default()
        })))
    }

    /// A check without an end that tells `says` how far it is.
    pub fn telling(says: impl Fn(usize, usize, &str) + Send + Sync + 'static) -> CheckTime {
        CheckTime(Some(Arc::new(Limits {
            says: Some(Box::new(says)),
            ..Limits::default()
        })))
    }

    /// The time of the check that this thread does. Outside a check it has no
    /// end and tells nobody.
    pub fn now() -> CheckTime {
        NOW.with_borrow(CheckTime::clone)
    }

    /// Does `work` on this thread with this time.
    pub fn during<T>(&self, work: impl FnOnce() -> T) -> T {
        /// Puts the time from before back, also after a panic.
        struct Before(CheckTime);
        impl Drop for Before {
            fn drop(&mut self) {
                NOW.set(std::mem::take(&mut self.0));
            }
        }
        let _before = Before(NOW.replace(self.clone()));
        let answer = work();
        // A mistake in one file can end the work before the last file.
        self.done(0, 0, "files");
        answer
    }

    /// Whether the time is over, so that the check leaves `file` out.
    pub fn leaves_out(&self, file: &str) -> bool {
        let Some(limits) = &self.0 else {
            return false;
        };
        let over = limits.until.is_some_and(|until| Instant::now() >= until);
        if over {
            let mut left = limits.left.lock().unwrap_or_else(PoisonError::into_inner);
            left.insert(file.to_string());
        }
        over
    }

    /// Tells that `done` of `all` files are done. `what` says what they are,
    /// such as "models and pictures". Both numbers are the same when the work
    /// is over.
    pub fn done(&self, done: usize, all: usize, what: &str) {
        if let Some(says) = self.0.as_ref().and_then(|limits| limits.says.as_ref()) {
            says(done, all, what);
        }
    }

    /// The files that the check left out, sorted.
    pub fn left_out(&self) -> Vec<String> {
        let Some(limits) = &self.0 else {
            return Vec::new();
        };
        let left = limits.left.lock().unwrap_or_else(PoisonError::into_inner);
        left.iter().cloned().collect()
    }
}
