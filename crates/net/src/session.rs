//! The game over a link (design sections 5 to 10, D5–D10, D13, D19–D20):
//! the host's `Server` and a player's `Client`, sans-IO like the rest of
//! the crate. Neither owns a clock or a socket: time comes in as
//! `NetTime`, datagrams go out through `poll_transmit`, and the caller
//! moves them over any `Transport`.
//!
//! The host's world is the only truth. The server hands the authority
//! loop each tick's commands and sends every client exact deltas of what
//! it stepped; a client rebuilds those snapshots bit for bit, predicts
//! its own seat ahead of the host by restoring the newest one and
//! stepping again, and draws everyone else between two of them. Module
//! installs run on every machine from the same announcement, so their
//! result is computed, not sent.
//!
//! - `msg`: the session's messages and frames;
//! - `cells_msg`: the messages and frames of a session with several active
//!   cells; `cells_rows`: the rows of each send; `crossings`: entities that
//!   go from one cell to another; `cells_probes` the evidence for them;
//! - `places`: where the cell of a player's character is in the galaxy, for the
//!   sky of open space;
//! - `contacts`: what the sensors of a player's craft have found, which only
//!   that player is told;
//! - `server`: seats, the input buffer, slack, snapshots, installs, the
//!   host's save copies to its players (I30 P17);
//! - `client`: joining, rebuilding, the clocks, prediction, presentation;
//!   `client::cells` the cells of the player's set; `cells_client` a plain
//!   client of the cell form for the probes;
//! - `clock`: the client's two timelines and how they are steered;
//! - `probes`: whole sessions over `io::SimNet` in virtual time, the
//!   evidence `kjk net session` runs;
//! - `rebase`: a client's rewind as a job, made in the caller or on a
//!   thread beside the frames (issue 229); `rewind_probes` its evidence;
//! - `sessions`: the sessions it plays on the determinism world and the
//!   checks every session's report must pass.

#[cfg(feature = "probes")]
pub mod cells_client;
pub mod cells_msg;
#[cfg(feature = "probes")]
pub(crate) mod cells_probes;
pub mod cells_rows;
pub mod client;
pub mod clock;
pub mod contacts;
#[cfg(feature = "probes")]
pub mod correct_probes;
pub mod crossings;
#[cfg(feature = "probes")]
pub mod crowd;
#[cfg(feature = "probes")]
pub mod digest;
mod doorways;
pub mod drawn;
#[cfg(feature = "probes")]
pub(crate) mod drawn_probes;
mod far_shots;
pub mod lobby;
#[cfg(feature = "probes")]
pub mod lobby_probes;
pub mod msg;
#[cfg(feature = "probes")]
pub(crate) mod notice_probes;
pub mod parts;
pub mod places;
pub mod ports;
#[cfg(feature = "probes")]
pub mod probes;
mod rebase;
#[cfg(feature = "probes")]
pub mod rewind_probes;
pub mod server;
#[cfg(feature = "probes")]
pub mod sessions;
mod spots;

use crate::NetTime;
use crate::handshake::Refusal;
use crate::link::Link;
use crate::wire::frame;

/// How old a press of a key can be when it counts. A key can be pressed in a
/// frame that makes no command (`client`), and a command can come after the step
/// of its tick (`server`). A connection that was held up for longer does not
/// carry out what was pressed meanwhile. A slow PC is no such connection: its
/// clock can be seconds behind the host, and what the player presses is new.
pub(crate) const PRESS_US: u64 = 250_000;

/// Packets a disconnect goes out in: nothing acks it, so it is repeated.
pub const DISCONNECTS: usize = 3;

/// The packets that tell the peer the session ended and why: a disconnect
/// frame in each of `DISCONNECTS` packets.
pub(crate) fn goodbye(link: &mut Link, now: NetTime, why: &Refusal) -> Vec<Vec<u8>> {
    let mut payload = Vec::new();
    why.encode(&mut payload);
    (0..DISCONNECTS)
        .filter_map(|_| {
            link.queue_unreliable(frame::DISCONNECT, &payload).ok()?;
            link.poll_transmit(now)
        })
        .collect()
}

pub use crate::worker::PendingSignal;
pub use client::{
    Cause, Client, ClientConfig, ClientEvent, ClientStats, ClockView, ComponentDesync, Frame,
    Memory, Mismatch,
};
pub use msg::{
    CopyAssembly, InstallRequest, LevelRequest, MAX_SAVE_PARTS, SAVE_PART, SavePart, Welcome,
};
pub use server::{
    CopyRefusal, CopySent, EncodeJob, EncodedJob, MAX_QUEUED_COPIES,
    MOD_COMPONENT_FRAME_WARN_BYTES, RECONNECT_US, SENT_AWAY_US, SeatKey, Server, ServerConfig,
    ServerEvent, ServerStats, TAKEOVER_QUIET_US,
};
