//! What a host with several cells takes for its step, for the search for what
//! each player needs and for the encoding, by the number of creatures and of
//! players (`kjk net host-time`). What the game's client takes for a frame, by
//! the number of creatures and of cells (`kjk net client-time`).

use net::session::client::RebaseOn;
use net::session::probes::conditions;
use net::session::{Client, ClientConfig};
use sim::{CellId, Seat};

use super::player::Player;
use super::rig::{Rig, Setup};
use super::sessions::{B, DOOR};

/// The players of the two sessions that are compared.
pub const PLAYERS: [u8; 2] = [1, 8];
/// How long each session is measured, in seconds.
const SECONDS: f64 = 8.0;
/// How often everybody goes to the other side while a client is measured.
const ROUNDS: u32 = 16;
/// The tick from which the host runs the other cells while a client is
/// measured. Until then the client fills its ring of the classic form.
const OTHERS_FROM: u64 = 1_000;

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

/// How long the game's client works for its frames, in microseconds.
#[derive(Debug, Clone, Copy)]
pub struct ClientTime {
    /// So many walk in each cell.
    pub creatures: u32,
    pub cells: usize,
    pub frames: usize,
    pub took: Times,
    pub longest: f64,
}

/// Plays a session with six players. Everybody walks to and fro, with several
/// cells through a doorway. One of the players has the game's client, and all
/// cells are in its set. The session begins in the classic form, and with one
/// cell it stays in it. Returns that player as it is at the end.
fn walk(creatures: u32, cells: usize, rebase_on: RebaseOn) -> Player {
    let cells = vec![(creatures, OTHERS_FROM); cells];
    let mut setup = Setup::row(6, conditions(40, 5, 0, 0), &cells);
    let others: Vec<CellId> = setup.cells[1..].iter().map(|cell| cell.id).collect();
    setup.added.windows = [(Seat(5), others.clone())].into();
    let mut rig = Rig::new(setup, |_| {});
    rig.gather(5);
    rig.gather_players(
        1,
        &ClientConfig {
            audit: false,
            keep: true,
            rebase_on,
            ..Player::config()
        },
    );
    for cell in others {
        rig.wait_live(5, cell);
    }
    rig.run(1.0);
    rig.players[0].frames_us.clear();
    for turn in 0..ROUNDS {
        let side = if turn % 2 == 0 { 40.0 } else { -40.0 };
        for seat in 0..6 {
            *rig.goal_of(seat) = Some(DOOR + side);
        }
        rig.run(1.0);
    }
    rig.players.remove(0)
}

/// The game's client at the end of a session with so many creatures in each of
/// its cells.
pub fn client_after(creatures: u32, cells: usize) -> Client {
    walk(creatures, cells, RebaseOn::Caller).client
}

/// How long the game's client works for its frames in such a session. It rewinds
/// and rebuilds on other threads, as it does in the game, and their work does
/// not count.
pub fn client_time(creatures: u32, cells: usize) -> ClientTime {
    let frames = walk(creatures, cells, RebaseOn::Thread).frames_us;
    ClientTime {
        creatures,
        cells,
        frames: frames.len(),
        took: times(frames.iter().copied()),
        longest: frames.iter().copied().fold(0.0, f64::max),
    }
}

/// The median and the slowest 1% of `all`.
pub fn times(all: impl IntoIterator<Item = f64>) -> Times {
    let mut all: Vec<f64> = all.into_iter().collect();
    all.sort_by(f64::total_cmp);
    [50, 99].map(|part| all.get(all.len() * part / 100).copied().unwrap_or(0.0))
}
