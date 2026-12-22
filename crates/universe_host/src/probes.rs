//! The evidence for the host's loop: whole sessions with several active cells
//! (`rig`), part of `kjk net probes`.

mod ahead;
mod changes;
mod compared;
mod drawn;
mod limits;
mod player;
mod players;
mod rig;
mod sessions;
mod times;
mod visitors;

use std::thread;

use net::probes::{Group, Probes};

pub use times::{ClientTime, HostTime, PLAYERS, client_time, host_time};

/// One session: its name, and what plays and checks it.
pub type Session = (&'static str, fn(&mut Probes));

/// The groups of probes in this crate, for `kjk net probes`.
pub fn groups() -> Vec<Group> {
    vec![("sessions with cells", || play(&sessions()))]
}

/// Every session.
pub fn sessions() -> Vec<Session> {
    [
        sessions::SESSIONS,
        changes::SESSIONS,
        limits::SESSIONS,
        players::SESSIONS,
        ahead::SESSIONS,
        visitors::SESSIONS,
    ]
    .concat()
}

/// Plays `sessions` at the same time, each on its own thread.
pub fn play(sessions: &[Session]) -> Probes {
    let mut all = Probes::default();
    thread::scope(|scope| {
        let threads: Vec<_> = (sessions.iter())
            .map(|(_, session)| {
                scope.spawn(move || {
                    let mut probes = Probes::default();
                    session(&mut probes);
                    probes
                })
            })
            .collect();
        for ((name, _), thread) in sessions.iter().zip(threads) {
            match thread.join() {
                Ok(probes) => all.extend(probes),
                Err(_) => all.check(name, "the session ends", false, "it panicked".into()),
            }
        }
    });
    all
}
