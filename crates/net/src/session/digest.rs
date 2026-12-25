//! Digests that show whether two builds send the same bytes.
//!
//! - `PacketDigest` covers every packet one client and its host sent each
//!   other after the handshake, in one direction. A session in virtual time
//!   is the same twice, so two builds that send the same packets have the
//!   same digests. `kjk net session` prints them and writes them to
//!   `facts.json`.
//! - `golden` covers the snapshot payloads made from recorded pairs of
//!   snapshots, without a link. `kjk net codec` prints it.
//!
//! A change of the game's rules changes the recorded worlds, and with them
//! every digest here. Compare two builds of the same rules.

use sim::TickInput;
use sim::determinism;

use super::msg::put_payload_body_for;
use crate::NetTime;
use crate::codec::{encode_frame, probes::determinism_run};
use crate::wire::{self, Class};

const SECOND_US: u64 = 1_000_000;
/// The length of a printed digest, in hexadecimal digits.
const SHOWN: usize = 16;

/// The packets sent in one direction after the handshake.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PacketDigest {
    pub packets: u64,
    pub bytes: u64,
    /// Every packet's bytes, in the order they were sent.
    pub content: String,
    /// The same with the time each packet was sent.
    pub timed: String,
    /// `timed` as it was at the end of each second, so that two runs show
    /// the first second in which they differ.
    pub seconds: Vec<String>,
}

/// A `PacketDigest` being made.
#[derive(Debug, Clone, Default)]
pub(crate) struct PacketLog {
    packets: u64,
    bytes: u64,
    content: blake3::Hasher,
    timed: blake3::Hasher,
    seconds: Vec<String>,
}

impl PacketLog {
    /// Counts a datagram sent at `now`, unless it belongs to the handshake.
    pub(crate) fn sent(&mut self, now: NetTime, datagram: &[u8]) {
        if matches!(wire::classify(datagram), Class::Handshake) {
            return;
        }
        self.close_seconds(now);
        self.packets += 1;
        self.bytes += datagram.len() as u64;
        let length = (datagram.len() as u64).to_le_bytes();
        self.timed.update(&now.0.to_le_bytes());
        for hasher in [&mut self.content, &mut self.timed] {
            hasher.update(&length);
            hasher.update(datagram);
        }
    }

    /// The digest of a session that ended at `end`.
    pub(crate) fn finish(mut self, end: NetTime) -> PacketDigest {
        self.close_seconds(end);
        PacketDigest {
            packets: self.packets,
            bytes: self.bytes,
            content: short(&self.content),
            timed: short(&self.timed),
            seconds: self.seconds,
        }
    }

    fn close_seconds(&mut self, now: NetTime) {
        while (self.seconds.len() as u64 + 1) * SECOND_US <= now.0 {
            self.seconds.push(short(&self.timed));
        }
    }
}

fn short(hasher: &blake3::Hasher) -> String {
    hasher.finalize().to_hex()[..SHOWN].to_string()
}

/// The payloads `golden` made: how many, their bytes together and their
/// digest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Golden {
    pub payloads: usize,
    pub bytes: usize,
    pub digest: String,
}

/// How many payloads `golden` makes.
pub const GOLDEN_PAIRS: usize = 200;
/// Ticks between two payloads of `golden`. The payloads reach past the
/// install, which comes after a third of the run.
const GOLDEN_EVERY: usize = 7;
/// How many ticks back a payload's baseline lies, taken in turn. `None` is a
/// keyframe.
const GOLDEN_BACK: [Option<usize>; 4] = [Some(2), Some(13), Some(64), None];
const GOLDEN_SEATS: u8 = 4;

/// Encodes `GOLDEN_PAIRS` snapshots of the pinned determinism world as the
/// host sends them, each against a baseline from `GOLDEN_BACK`.
pub fn golden() -> Golden {
    let run = determinism_run(GOLDEN_SEATS, (GOLDEN_PAIRS * GOLDEN_EVERY) as u64);
    let pilot = determinism::Setup::pinned().pilot;
    let commands =
        |shot: usize| determinism::pilot(pilot, run.shots[shot].stepped.tick, GOLDEN_SEATS);
    let mut hasher = blake3::Hasher::new();
    let mut bytes = 0;
    for pair in 0..GOLDEN_PAIRS {
        let now = (pair + 1) * GOLDEN_EVERY;
        let shot = &run.shots[now];
        let base = GOLDEN_BACK[pair % GOLDEN_BACK.len()]
            .and_then(|back| now.checked_sub(back))
            .filter(|&base| run.shots[base].epoch == shot.epoch);
        let mut frame = Vec::new();
        encode_frame(
            shot.epoch,
            &shot.stepped,
            base.map(|base| &run.shots[base].stepped),
            &mut frame,
        );
        let mut payload = Vec::new();
        let before = base.map_or_else(TickInput::default, commands);
        put_payload_body_for(&mut payload, &frame, &commands(now), &before, None);
        bytes += payload.len();
        hasher.update(&(payload.len() as u64).to_le_bytes());
        hasher.update(&payload);
    }
    Golden {
        payloads: GOLDEN_PAIRS,
        bytes,
        digest: short(&hasher),
    }
}
