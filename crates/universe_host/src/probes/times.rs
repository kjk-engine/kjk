//! What a host with several cells takes for its step, for the search for what
//! each player needs and for the encoding, by the number of creatures and of
//! players (`kjk net host-time`).

use net::session::probes::conditions;

use super::rig::{Rig, Setup};
use super::sessions::B;

/// The players of the two sessions that are compared.
pub const PLAYERS: [u8; 2] = [1, 8];
/// How long each session is measured, in seconds.
const SECONDS: f64 = 8.0;

/// The median and the slowest 1% of some times, in microseconds.
pub type Times = [f64; 2];

/// One session.
#[derive(Debug, Clone, Copy)]
pub struct HostTime {
    pub creatures: u32,
    pub players: u8,
    /// How many sends to all players were measured.
    pub sends: usize,
    pub step: Times,
    pub interest: Times,
    /// The encoding of one send to all players.
    pub encode: Times,
}

/// Plays a session with two cells. `creatures` creatures walk in the cell of
/// the players' characters, and the clients have the other cell too.
pub fn host_time(creatures: u32, players: u8) -> HostTime {
    let cells = [(creatures, 0), (0, 0)];
    let mut rig = Rig::new(Setup::row(players, conditions(40, 5, 0, 0), &cells), |_| {});
    rig.gather(usize::from(players));
    for seat in 0..players {
        rig.wait_live(seat, B);
    }
    rig.run(1.0);
    rig.took.clear();
    rig.jobs.clear();
    rig.run(SECONDS);
    let all = |job: &&(usize, f64)| job.0 == usize::from(players);
    let encoded: Vec<f64> = (rig.jobs.iter().filter(all)).map(|(_, us)| *us).collect();
    HostTime {
        creatures,
        players,
        sends: encoded.len(),
        step: times(rig.took.iter().map(|took| took.step_us as f64)),
        interest: times(rig.took.iter().map(|took| took.view_us as f64)),
        encode: times(encoded),
    }
}

/// The median and the slowest 1% of `all`.
pub fn times(all: impl IntoIterator<Item = f64>) -> Times {
    let mut all: Vec<f64> = all.into_iter().collect();
    all.sort_by(f64::total_cmp);
    [50, 99].map(|part| all.get(all.len() * part / 100).copied().unwrap_or(0.0))
}
