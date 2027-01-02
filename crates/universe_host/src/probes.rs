//! The evidence for the host's loop: whole sessions with several active cells
//! (`rig`), part of `kjk net probes`.

mod ahead;
mod areas;
mod bad_link;
mod changes;
mod characters;
mod compared;
mod corrections;
pub mod craft;
mod drawn;
mod fights;
mod hostile;
pub mod liar;
mod limits;
mod modules;
mod places;
pub mod player;
mod players;
pub mod rig;
mod saving;
mod sessions;
mod ship;
mod times;
mod visitors;
mod waits;

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::{iter, thread};

use net::probes::{Group, Probes};

pub use bad_link::bad_link;
pub use hostile::hostile_cells;
pub use places::{Plan, places};
pub use times::{ClientTime, HostTime, PLAYERS, client_after, client_time, host_time};

/// One session: its name, and what plays and checks it.
pub type Session = (&'static str, fn(&mut Probes));

/// The groups of probes in this crate, for `kjk net probes`. The one that needs
/// the most memory goes first, so that the others use the same memory again.
pub fn groups() -> Vec<Group> {
    vec![
        ("a crowd with cells", || play(&[limits::CROWD])),
        ("a crowd in front of an area", || play(&[limits::FULL_AREA])),
        ("sessions with cells", || play(&sessions())),
    ]
}

/// The sessions with 64 players. Each of them needs 3 GB.
pub fn crowds() -> Vec<Session> {
    vec![limits::CROWD, limits::FULL_AREA]
}

/// Every session but those with a crowd.
pub fn sessions() -> Vec<Session> {
    [
        sessions::SESSIONS,
        changes::SESSIONS,
        areas::SESSIONS,
        limits::SESSIONS,
        hostile::SESSIONS,
        waits::SESSIONS,
        players::SESSIONS,
        ahead::SESSIONS,
        fights::SESSIONS,
        ship::SESSIONS,
        visitors::SESSIONS,
        characters::SESSIONS,
        saving::SESSIONS,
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
    let played = in_pool(sessions.len(), AT_ONCE, |at| {
        let mut probes = Probes::default();
        sessions[at].1(&mut probes);
        probes
    });
    let mut all = Probes::default();
    for ((name, _), probes) in sessions.iter().zip(played) {
        match probes {
            Some(probes) => all.extend(probes),
            None => all.check(name, "the session ends", false, "it panicked".into()),
        }
    }
    all
}

/// Plays `count` sessions, `at_once` at a time. `play` gets the number of a
/// session. The results are in the order of the numbers, and one that panicked
/// is None.
fn in_pool<T: Send>(
    count: usize,
    at_once: usize,
    play: impl Fn(usize) -> T + Sync,
) -> Vec<Option<T>> {
    let taken = AtomicUsize::new(0);
    let next = || Some(taken.fetch_add(1, Ordering::Relaxed)).filter(|at| *at < count);
    let play_one = |at| (at, catch_unwind(AssertUnwindSafe(|| play(at))).ok());
    let play_some = || iter::from_fn(next).map(play_one).collect::<Vec<_>>();
    let mut played: Vec<_> = thread::scope(|scope| {
        let threads: Vec<_> = (0..at_once).map(|_| scope.spawn(play_some)).collect();
        let done = threads.into_iter().map(|thread| thread.join());
        done.flat_map(|some| some.expect("no session panics here"))
            .collect()
    });
    played.sort_by_key(|(at, _)| *at);
    played.into_iter().map(|(_, one)| one).collect()
}
