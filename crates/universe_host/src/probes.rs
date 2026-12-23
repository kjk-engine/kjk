//! The evidence for the host's loop: whole sessions with several active cells
//! (`rig`), part of `kjk net probes`.

mod ahead;
mod bad_link;
mod changes;
mod compared;
mod corrections;
pub mod craft;
mod drawn;
mod limits;
mod modules;
mod places;
mod player;
mod players;
mod rig;
mod sessions;
mod times;
mod visitors;
mod waits;

use std::{iter, sync::Mutex, thread};

use net::probes::{Group, Probes};

pub use bad_link::bad_link;
pub use places::{Plan, places};
pub use times::{ClientTime, HostTime, PLAYERS, client_time, host_time};

/// One session: its name, and what plays and checks it.
pub type Session = (&'static str, fn(&mut Probes));

/// The groups of probes in this crate, for `kjk net probes`.
pub fn groups() -> Vec<Group> {
    vec![
        ("sessions with cells", || play(&sessions())),
        ("a crowd with cells", || play(&[limits::CROWD])),
    ]
}

/// Every session but the one with a crowd.
pub fn sessions() -> Vec<Session> {
    [
        sessions::SESSIONS,
        changes::SESSIONS,
        limits::SESSIONS,
        waits::SESSIONS,
        players::SESSIONS,
        ahead::SESSIONS,
        visitors::SESSIONS,
    ]
    .concat()
}

/// How many sessions play at the same time. Each keeps the last worlds of its
/// host to compare them with the clients' snapshots, and the largest needs
/// 1.5 GB for them.
const AT_ONCE: usize = 2;

/// Plays `sessions`, [`AT_ONCE`] at a time. The checks are in the order of
/// `sessions`.
pub fn play(sessions: &[Session]) -> Probes {
    let waiting = Mutex::new(sessions.iter().enumerate());
    let next = || waiting.lock().expect("no session panics here").next();
    let mut played: Vec<_> = thread::scope(|scope| {
        let play_some = || {
            let some = iter::from_fn(next).map(|(at, (_, session))| (at, play_one(*session)));
            some.collect::<Vec<_>>()
        };
        let threads: Vec<_> = (0..AT_ONCE).map(|_| scope.spawn(play_some)).collect();
        let done = threads.into_iter().map(|thread| thread.join());
        done.flat_map(|some| some.expect("no session panics here"))
            .collect()
    });
    played.sort_by_key(|(at, _)| *at);
    let mut all = Probes::default();
    for (at, probes) in played {
        match probes {
            Some(probes) => all.extend(probes),
            None => all.check(
                sessions[at].0,
                "the session ends",
                false,
                "it panicked".into(),
            ),
        }
    }
    all
}

/// The checks of one session, or `None` when it panicked.
fn play_one(session: fn(&mut Probes)) -> Option<Probes> {
    let thread = thread::spawn(move || {
        let mut probes = Probes::default();
        session(&mut probes);
        probes
    });
    thread.join().ok()
}
