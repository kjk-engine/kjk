//! Large snapshots in parts.
//!
//! The reliable channel is in order, so every message after a snapshot
//! waits until the snapshot's last byte has arrived. A keyframe of 300 KiB
//! needs about three seconds on a link of 1 Mbps. A large snapshot
//! therefore goes in parts of `PART` bytes, and at most about one round
//! trip of them is on its way at a time (`Large::send`). A notice, a sound
//! or a save's end goes between two parts.
//!
//! What goes in parts: a keyframe of more than `PART` bytes, and a
//! difference that needs more than `MAX_FRAGMENTS` fragments. A client in
//! the host's own process gets both as one message, up to the longest
//! message (`whole_limit`).
//!
//! The parts join to a snapshot in the cell form (`codec::encode_cell`)
//! with the seats' commands after it:
//!
//! ```text
//! message 29 = cell varint (0 in a classic session), epoch u16,
//!              tick varint, part varint, parts varint, bytes
//! joined     = cell form (back varint, check 8, varint(len) exact),
//!              seats varint, (seat u8, command)*,
//!              waiting varint, (rows between it and the one before varint)*,
//!              varint(len) what the player only sees   (always empty yet)
//!              varint(len) what only the player knows  (always empty yet)
//! ```
//!
//! The waiting rows are those that the client is shown in an older state
//! (`codec::CellState::waiting`). A keyframe has none, and neither has a
//! classic session.
//!
//! A client that is sent a large snapshot gets no difference until it has
//! that snapshot (`Large::base_ready`), so at most one large snapshot is on
//! its way to it.
//!
//! In a session with several active cells the parts for a cell in which the
//! player's body is not wait for each other (`HalfRate`), so that they leave
//! half of the link's rate to the body's cell.
//!
//! A difference that is too long for one datagram, but not for parts, goes in
//! fragments, which `Fragments` joins on the client.

use std::collections::VecDeque;

use super::msg::{FRAGMENT, MAX_FRAGMENTS, Message};
use crate::NetTime;
use crate::link::Link;
use crate::wire::{MAX_MESSAGE, Reader, WireError, put_varint};

/// Bytes in every part but the last: 62 ms of the default send rate.
pub const PART: usize = 16 * 1024;
/// The most parts of one large message: 32 MiB, which is also the most a
/// client unpacks (`codec::MAX_DELTA`).
pub const MAX_PARTS: usize = 2048;

/// The longest payload sent whole: to a client in the host's own process
/// (`own`) as one message, to any other as one message of a keyframe or in
/// the fragments of a difference.
pub fn whole_limit(own: bool, keyframe: bool) -> usize {
    match (own, keyframe) {
        // The message's type takes a byte.
        (true, _) => MAX_MESSAGE - 1,
        (false, true) => PART,
        (false, false) => MAX_FRAGMENTS * FRAGMENT,
    }
}

/// One part of something large: part `part` of `parts`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Part<'a> {
    pub part: usize,
    pub parts: usize,
    pub bytes: &'a [u8],
}

impl<'a> Part<'a> {
    /// Part `part` of `whole`, if it has so many.
    pub fn of(whole: &'a [u8], part: usize) -> Option<Part<'a>> {
        Some(Part {
            part,
            parts: whole.len().div_ceil(PART),
            bytes: whole.chunks(PART).nth(part)?,
        })
    }

    /// Appends the part's number, the number of parts and the bytes.
    pub fn put(&self, out: &mut Vec<u8>) {
        put_varint(out, self.part as u64);
        put_varint(out, self.parts as u64);
        out.extend_from_slice(self.bytes);
    }

    /// Reads a part, which ends the message. Every part but the last has
    /// `PART` bytes, and none is empty.
    pub fn read(input: &mut Reader<'a>, what: &'static str) -> Result<Part<'a>, WireError> {
        let part = input.count(what, MAX_PARTS)?;
        let parts = input.count(what, MAX_PARTS)?;
        let bytes = input.rest();
        let full = part + 1 == parts || bytes.len() == PART;
        if part >= parts || bytes.is_empty() || bytes.len() > PART || !full {
            return Err(WireError::Invalid { what });
        }
        Ok(Part { part, parts, bytes })
    }
}

/// Something large coming in part by part, in order (the reliable
/// channel's). It is kept whole or not at all. `K` tells two of them apart.
#[derive(Debug)]
pub struct Assembly<K> {
    /// What is being joined, the part expected next and the number of
    /// parts.
    next: Option<(K, usize, usize)>,
    bytes: Vec<u8>,
}

impl<K> Default for Assembly<K> {
    fn default() -> Assembly<K> {
        Assembly {
            next: None,
            bytes: Vec::new(),
        }
    }
}

impl<K: PartialEq> Assembly<K> {
    /// Takes `part` of `key`, and returns the whole when it was the last. A
    /// part that does not follow the one before drops what was held. A
    /// first part (another whole, after a cut) then begins anew, and any
    /// other is dropped too. So at most `MAX_PARTS` parts are held.
    pub fn take(&mut self, key: K, part: &Part<'_>) -> Option<Vec<u8>> {
        let next = Some((key, part.part, part.parts));
        if self.next != next {
            self.bytes.clear();
            if part.part != 0 {
                self.next = None;
                return None;
            }
        }
        self.bytes.extend_from_slice(part.bytes);
        if part.part + 1 == part.parts {
            self.next = None;
            return Some(std::mem::take(&mut self.bytes));
        }
        self.next = next.map(|(key, part, parts)| (key, part + 1, parts));
        None
    }

    /// Bytes held of what is not whole yet.
    pub fn held(&self) -> usize {
        self.bytes.len()
    }
}

/// `Message::CellSnapshot`: a part of a large snapshot of `tick`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CellPart<'a> {
    /// The cell the snapshot is of: 0 in a classic session.
    pub cell: u32,
    /// The install epoch.
    pub epoch: u16,
    pub tick: u64,
    pub part: Part<'a>,
}

/// A large snapshot on its way to a client.
#[derive(Debug)]
pub struct Sender {
    /// The cell the snapshot is of: 0 in a classic session.
    pub cell: u32,
    pub epoch: u16,
    pub tick: u64,
    /// The joined bytes.
    pub bytes: Vec<u8>,
    pub kind: Kind,
}

/// What a large snapshot is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Against a snapshot the client has.
    Difference,
    Keyframe,
    /// The keyframe of an install's result, which the client keeps unread
    /// until it has built the module.
    Install,
}

/// The large snapshots of one client, and what waits for them.
#[derive(Debug, Default)]
pub struct Large {
    /// The one being sent, and its next part.
    sender: Option<(Sender, usize)>,
    /// Messages that name the snapshot being sent and so go after its last
    /// part, the oldest first: a hold, and the resume after it.
    pub behind: VecDeque<Vec<u8>>,
    /// The message that ends the last snapshot sent here, until the client
    /// acks it, and what that snapshot is.
    last: Option<(u16, Kind)>,
    /// The client may not have the snapshot that its next difference would
    /// be made against.
    awaits_base: bool,
    /// The keyframe of the newest install has not reached the client.
    awaits_install: bool,
    /// The client has not told that it loaded the newest install's result.
    uncommitted: bool,
}

impl Large {
    /// The most bytes a message has before a part's own: the message's
    /// type, the cell, the epoch, the tick, the part and the number of
    /// parts.
    pub const HEAD: usize = 1 + 5 + 2 + 10 + 2 + 2;

    /// Whether the client has the snapshot its next difference is made
    /// against. None is sent before that.
    pub fn base_ready(&self) -> bool {
        !self.awaits_base
    }

    /// The client has it.
    pub fn base_arrived(&mut self) {
        self.awaits_base = false;
    }

    /// A new epoch began with an install's result. The client makes it by
    /// itself, or it is sent the keyframe (`whole`).
    pub fn installed(&mut self, whole: bool) {
        *self = Large {
            awaits_base: true,
            awaits_install: whole,
            uncommitted: true,
            ..Large::default()
        };
    }

    /// The client told that it loaded the install's result.
    pub fn committed(&mut self) {
        self.uncommitted = false;
    }

    /// Whether the client still builds the newest install, so it may not
    /// have the install's result.
    pub fn uncommitted(&self) -> bool {
        self.uncommitted
    }

    /// Whether the client still waits for the keyframe of the install.
    pub fn awaits_install(&self) -> bool {
        self.awaits_install
    }

    /// Whether a snapshot has parts left to send.
    pub fn sending(&self) -> bool {
        self.sender.is_some()
    }

    /// Whether a keyframe in parts is on its way: not all of it sent, or
    /// not all of it acked.
    pub fn brings_keyframe(&self) -> bool {
        let sending = self.sender.as_ref().map(|(sender, _)| sender.kind);
        let kind = sending.or(self.last.map(|(_, kind)| kind));
        kind.is_some_and(|kind| kind != Kind::Difference)
    }

    /// Starts `sender`'s snapshot in place of any other.
    pub fn start(&mut self, sender: Sender) {
        self.sender = Some((sender, 0));
        self.last = None;
        self.awaits_base = true;
    }

    /// A keyframe went whole in message `id`.
    pub fn sent_whole(&mut self, id: u16, kind: Kind) {
        self.last = (kind == Kind::Install).then_some((id, kind));
        self.awaits_base = kind == Kind::Install;
    }

    /// Drops the parts not sent yet, and what waits behind them.
    pub fn cancel(&mut self) {
        self.sender = None;
        self.last = None;
        self.behind.clear();
    }

    /// Sends the next parts, as long as less than one round trip of data
    /// and one part are on their way. Returns how many it sent.
    pub fn send(&mut self, link: &mut Link) -> u64 {
        self.send_at_most(link, u64::MAX)
    }

    /// `send` for a cell in which the player's body is not, while the body's
    /// cell runs: one part, once `half` has room for it. Until then the peer
    /// must also have confirmed most of the data before it: at most a quarter
    /// of a round trip of data may be on its way. A link that is slower than
    /// its rate says so in this way, and a notice does not wait behind many
    /// parts.
    pub fn send_beside(&mut self, now: NetTime, half: &mut HalfRate, link: &mut Link) -> u64 {
        if now < half.free_at || link.unacked_bytes() > link.round_trip_bytes() / 4 {
            return 0;
        }
        let before = link.unacked_bytes();
        let sent = self.send_at_most(link, 1);
        half.spend(now, link.unacked_bytes() - before, link.rate());
        sent
    }

    fn send_at_most(&mut self, link: &mut Link, most: u64) -> u64 {
        let mut sent = 0;
        while let Some((sender, next)) = &mut self.sender
            && sent < most
            && link.unacked_bytes() < link.round_trip_bytes().saturating_add(PART)
        {
            let Some(part) = Part::of(&sender.bytes, *next) else {
                self.sender = None;
                break;
            };
            let message = Message::CellSnapshot(CellPart {
                cell: sender.cell,
                epoch: sender.epoch,
                tick: sender.tick,
                part,
            });
            let Ok(id) = link.send_reliable(&message.to_bytes()) else {
                break;
            };
            sent += 1;
            *next += 1;
            if *next == part.parts {
                self.last = Some((id, sender.kind));
                self.sender = None;
            }
        }
        sent
    }

    /// Whether `send` would send a part now.
    pub fn can_send(&self, link: &Link) -> bool {
        self.sender.is_some()
            && link.unacked_bytes() < link.round_trip_bytes().saturating_add(PART)
            && link.has_room(PART + Large::HEAD)
    }

    /// Takes the client's acks after a packet of its came in. A client that
    /// has the last part has the snapshot, whether or not its confirmation
    /// arrives: while it builds its level, that is one packet which can be
    /// lost. An install's keyframe is different, because the client reads
    /// it only once it has built the module.
    pub fn heard(&mut self, link: &Link) {
        if let Some((id, kind)) = self.last
            && !link.awaits_ack(id)
        {
            self.last = None;
            match kind {
                Kind::Install => self.awaits_install = false,
                Kind::Keyframe | Kind::Difference => self.awaits_base = false,
            }
        }
    }
}

/// When the next part may go that is not for the cell of the player's body.
/// All other cells of a connection share one. Each part waits twice as long
/// as the link needs for the part before, so the parts take at most half of
/// the link's rate.
#[derive(Debug, Default)]
pub struct HalfRate {
    free_at: NetTime,
}

impl HalfRate {
    /// When the next part may go.
    pub fn free_at(&self) -> NetTime {
        self.free_at
    }

    fn spend(&mut self, now: NetTime, bytes: usize, rate: Option<u64>) {
        let us = rate.map_or(0, |rate| 2_000_000 * bytes as u64 / rate.max(1));
        self.free_at = now.plus(us);
    }
}

/// The most snapshots of one cell that a client joins at once.
const JOINING: usize = 4;

/// The differences of one cell that come in fragments, each in a datagram of
/// its own.
#[derive(Debug, Default)]
pub struct Fragments {
    /// The tick of each and its fragments, the oldest arrival first.
    joining: VecDeque<(u64, Vec<Option<Vec<u8>>>)>,
}

impl Fragments {
    /// Takes fragment `index` of the `count` of `tick`. Returns the whole when
    /// it was the last one missing. A fragment with another count than the
    /// ones before it is an error.
    pub fn take(
        &mut self,
        tick: u64,
        index: usize,
        count: usize,
        bytes: &[u8],
    ) -> Result<Option<Vec<u8>>, WireError> {
        let wrong = WireError::Invalid { what: "fragment" };
        let at = match self.joining.iter().position(|(held, _)| *held == tick) {
            Some(at) => at,
            None => {
                if self.joining.len() == JOINING {
                    self.joining.pop_front();
                }
                self.joining.push_back((tick, vec![None; count]));
                self.joining.len() - 1
            }
        };
        let parts = &mut self.joining[at].1;
        if parts.len() != count {
            return Err(wrong);
        }
        let part = parts.get_mut(index).ok_or(wrong)?;
        if part.is_none() {
            *part = Some(bytes.to_vec());
        }
        if parts.iter().any(Option::is_none) {
            return Ok(None);
        }
        let whole = self.joining.remove(at);
        Ok(whole.map(|(_, parts)| parts.into_iter().flatten().flatten().collect()))
    }

    /// Snapshots that wait for fragments.
    pub fn len(&self) -> usize {
        self.joining.len()
    }

    pub fn is_empty(&self) -> bool {
        self.joining.is_empty()
    }

    pub fn clear(&mut self) {
        self.joining.clear();
    }
}
