//! The highest rate at which the host sends to one player.
//!
//! The link has a rate of its own, which follows what the path to the player can
//! take. It counts only the reliable messages. This one counts every byte of
//! every datagram, without the headers of UDP and IP. A host with many players
//! sets it so that they all fit in its connection.
//!
//! While a player's rate is used up nothing is encoded for that player. The
//! snapshot that goes next is then the newest one.

use sim::Seat;

use super::Server;
use crate::{NetTime, Peer};

/// What a player can be sent at once after a quiet time, in microseconds of the
/// rate.
const BURST_US: u64 = 20_000;
/// The lowest rate that a host can set, in bytes per second. It is 8 datagrams
/// of the longest kind. With less a player would lose the connection.
pub const LEAST_RATE: u64 = 10_000;

/// One player's highest rate, and when it lets the next datagram through.
#[derive(Debug, Default)]
pub(super) struct Throttle {
    /// Bytes per second. None is no limit.
    most: Option<u64>,
    free_at: NetTime,
}

impl Throttle {
    pub fn new(most: Option<u64>) -> Throttle {
        Throttle {
            most: most.map(|most| most.max(LEAST_RATE)),
            free_at: NetTime(0),
        }
    }

    /// The bytes that each send can have when one goes every `every_us` microseconds, if there is
    /// a limit.
    pub fn per_send(&self, every_us: u64) -> Option<usize> {
        usize::try_from(self.most? * every_us / 1_000_000).ok()
    }

    pub fn blocked(&self, now: NetTime) -> bool {
        self.most.is_some() && now < self.free_at
    }

    /// `wanted`, or the time at which the rate allows it.
    pub fn from(&self, wanted: NetTime) -> NetTime {
        match self.most {
            Some(_) => wanted.max(self.free_at),
            None => wanted,
        }
    }

    /// A datagram of so many bytes was sent.
    pub fn sent(&mut self, now: NetTime, bytes: usize) {
        if let Some(most) = self.most {
            let from = self.free_at.max(NetTime(now.0.saturating_sub(BURST_US)));
            self.free_at = from.plus(1_000_000 * bytes as u64 / most);
        }
    }
}

impl Server {
    /// The rate of the player `peer` in `seat`.
    pub(super) fn throttle_of(&self, peer: Peer, seat: Seat) -> Throttle {
        let most = self.highest_rates.get(&seat).copied();
        Throttle::new(most.filter(|_| !self.in_process.contains(&peer)))
    }

    /// Sets the most bytes per second that the host sends to the player in
    /// `seat`, or no limit. It is for the seat, so a player who comes back has
    /// it too. The host's own player has no limit.
    pub fn set_highest_rate(&mut self, seat: Seat, most: Option<u64>) {
        match most {
            Some(most) => self.highest_rates.insert(seat, most),
            None => self.highest_rates.remove(&seat),
        };
        let slot = self.connections.get(usize::from(seat.0));
        let peer = slot.and_then(Option::as_ref).map(|slot| slot.peer);
        if let Some(peer) = peer {
            let throttle = self.throttle_of(peer, seat);
            if let Some(conn) = self.connection_mut(peer) {
                conn.throttle = throttle;
            }
        }
    }
}
