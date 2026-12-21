//! The network layer: how the host's world reaches every player's
//! machine exactly, and their commands reach the host. The design, its
//! decisions and why are in `docs/NET.md`.
//!
//! Sans-IO: nothing here reads a clock or a socket. Endpoints are state
//! machines fed with bytes and a time (`NetTime`) and asked what to send;
//! a `Transport` moves datagrams (a UDP socket, in-process channels, or a
//! virtual network in virtual time). So a whole session, loss and all, can
//! run in one thread from a seed, and runs the same every time.
//!
//! Layers, lowest first:
//! - `wire`: the packet header, frames and varints; decoders over `&[u8]`
//!   that return errors and never panic;
//! - `link`: one peer: sequence numbers, acks, RTT, jitter and loss, the
//!   reliable ordered channel with slicing, keepalive and timeout;
//! - `handshake`: hello, challenge, connect, accept or a typed refusal;
//! - `codec`: snapshots as exact deltas against a snapshot the peer has;
//! - `session`: the game over a link: the host's `Server` and a player's
//!   `Client` (seats, commands, clocks, prediction, installs);
//! - `netem`: latency, jitter, loss, duplication, reordering, a rate cap;
//! - `io`: the transports (`Loopback`, `SimNet`, `Udp`, `Steam`, and
//!   `Socket`, a session's UDP and Steam together);
//! - `probes`: the layer's evidence, run by `kjk net probes`.

pub mod codec;
pub mod handshake;
pub mod io;
pub mod link;
pub mod mod_sync;
pub mod netem;
#[cfg(feature = "probes")]
pub mod probes;
#[cfg(feature = "relay")]
pub mod relay_peer;
#[cfg(all(feature = "probes", feature = "relay"))]
pub mod relay_probes;
pub mod session;
#[cfg(feature = "relay")]
pub mod stun;
pub mod wire;
mod worker;

use std::net::SocketAddr;

/// The most a datagram carries (UDP payload): stays below PPPoE/WireGuard/VPN
/// inner MTUs (`1120` B) as well as IPv6's minimum MTU, so no path fragments.
pub const MAX_DATAGRAM: usize = 1120;

/// A moment in microseconds on a monotonic clock the caller keeps (the
/// wall clock over a socket, virtual time over `io::SimNet`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct NetTime(pub u64);

impl NetTime {
    pub fn from_millis(ms: u64) -> NetTime {
        NetTime(ms * 1000)
    }

    /// Microseconds from `earlier` to this, 0 if it is later.
    pub fn since(self, earlier: NetTime) -> u64 {
        self.0.saturating_sub(earlier.0)
    }

    pub fn plus(self, micros: u64) -> NetTime {
        NetTime(self.0.saturating_add(micros))
    }
}

/// Who a datagram comes from or goes to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Peer {
    /// A socket address.
    Addr(SocketAddr),
    /// An endpoint in this process (`io::Loopback`, `io::SimNet`).
    Local(u32),
    /// A player's Steam ID (`io::Steam`).
    Steam(u64),
    /// A player reached by join-code relay (`io::Relay`): sequential guest ID
    /// on the host, or packed room code on a guest.
    Relay(u64),
}

impl std::fmt::Display for Peer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Peer::Addr(address) => address.fmt(f),
            Peer::Local(index) => write!(f, "local {index}"),
            Peer::Steam(id) => f.write_str(&steam_address(*id)),
            Peer::Relay(id) => match decode_relay_code(*id) {
                Some(code) => f.write_str(&relay_code_address(&code)),
                None => write!(f, "relay:{id}"),
            },
        }
    }
}

/// The prefix of a Steam ID written as an address.
const STEAM_PREFIX: &str = "steam:";
/// The prefix of a relay join code written as an address.
const RELAY_CODE_PREFIX: &str = "code:";
/// Unambiguous 31-character alphabet used for 6-character join codes (`XXX-XXX`).
pub const RELAY_CODE_ALPHABET: &str = "23456789ABCDEFGHJKMNPQRSTUVWXYZ";
/// High tag byte distinguishing packed room codes from sequential guest IDs.
const PACKED_CODE_TAG: u8 = b'R';

/// A Steam ID as an address a player types or Steam hands over.
pub fn steam_address(id: u64) -> String {
    format!("{STEAM_PREFIX}{id}")
}

/// The Steam ID a `steam:<id>` address names. `steam:` may be in any case,
/// because the join screen types every letter as a capital.
pub fn parse_steam(address: &str) -> Option<u64> {
    let prefix = address.get(..STEAM_PREFIX.len())?;
    if !prefix.eq_ignore_ascii_case(STEAM_PREFIX) {
        return None;
    }
    address[STEAM_PREFIX.len()..]
        .parse()
        .ok()
        .filter(|&id| id != 0)
}

/// A join code formatted as a `code:XXX-XXX` address.
pub fn relay_code_address(code: &str) -> String {
    format!("{RELAY_CODE_PREFIX}{code}")
}

/// Parses either `code:XXX-XXX` / `code:XXXXXX` (case-insensitive) or a bare
/// hyphenated join code `XXX-XXX` into its canonical uppercase `XXX-XXX` form.
pub fn parse_relay_code(input: &str) -> Option<String> {
    let trimmed = input.trim();
    let (explicit, rest) = if trimmed
        .as_bytes()
        .get(..5)
        .is_some_and(|p| p.eq_ignore_ascii_case(RELAY_CODE_PREFIX.as_bytes()))
    {
        (true, trimmed[5..].trim())
    } else {
        (false, trimmed)
    };

    if !explicit {
        // Require the `XXX-XXX` hyphenated form when unprefixed so plain 6-char
        // hostnames or Steam friend names are never misread as join codes.
        let bytes = rest.as_bytes();
        if bytes.len() != 7 || bytes[3] != b'-' {
            return None;
        }
    }

    let cleaned: String = rest
        .chars()
        .filter(|c| *c != '-' && !c.is_whitespace())
        .map(|c| c.to_ascii_uppercase())
        .collect();
    if cleaned.len() != 6 || !cleaned.chars().all(|c| RELAY_CODE_ALPHABET.contains(c)) {
        return None;
    }
    Some(format!("{}-{}", &cleaned[..3], &cleaned[3..]))
}

/// Packs a canonical `XXX-XXX` join code into a `Peer::Relay` `u64` identifier.
pub fn encode_relay_code(input: &str) -> Option<u64> {
    let code = parse_relay_code(input)?;
    let raw: Vec<u8> = code.bytes().filter(|&b| b != b'-').collect();
    if raw.len() != 6 {
        return None;
    }
    let mut bytes = [0u8; 8];
    bytes[0..6].copy_from_slice(&raw);
    bytes[7] = PACKED_CODE_TAG;
    Some(u64::from_le_bytes(bytes))
}

/// Unpacks a `Peer::Relay` identifier back into its canonical `XXX-XXX` code,
/// returning `None` for host-assigned sequential guest IDs (`1, 2, ...`).
pub fn decode_relay_code(id: u64) -> Option<String> {
    let bytes = id.to_le_bytes();
    if bytes[7] != PACKED_CODE_TAG || bytes[6] != 0 {
        return None;
    }
    let raw = std::str::from_utf8(&bytes[0..6]).ok()?;
    if !raw.chars().all(|c| RELAY_CODE_ALPHABET.contains(c)) {
        return None;
    }
    Some(format!("{}-{}", &raw[..3], &raw[3..]))
}

/// One datagram received, stamped with when it arrived (as close to the
/// socket as the transport can: jitter is measured from it).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Datagram {
    pub from: Peer,
    pub at: NetTime,
    pub bytes: Vec<u8>,
}

/// Moves datagrams. Sending never blocks and may drop (UDP's contract);
/// receiving returns what has arrived by now, oldest first.
pub trait Transport {
    /// This end's own address.
    fn local(&self) -> Peer;
    fn send(&mut self, to: Peer, bytes: &[u8]);
    fn recv(&mut self) -> Option<Datagram>;
}
