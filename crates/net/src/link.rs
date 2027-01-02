//! One peer's connection: packet numbers and acks, RTT, jitter and loss,
//! the reliable ordered channel, keepalive and timeout (design sections
//! 4 and 9). Sans-IO: `receive` takes a datagram and the time it arrived,
//! `poll_transmit` gives the next datagram to send, `next_deadline` says
//! when to ask again.
//!
//! **Packets and acks.** Every packet has the next number (`u16`,
//! wrapping) and repeats which of the peer's packets this side has
//! received: the newest and a bit for each of the 32 before it, with how
//! long ago the newest arrived. So a lost ack costs nothing, and the
//! round trip is measured without shared clocks: the time from sending a
//! packet to its first ack, minus the delay the peer reports. A packet
//! that carries frames asks for an ack; one is sent within
//! `Config::max_ack_delay_us` even when there is nothing else to say.
//!
//! **RTT and loss.** RTT is smoothed (1/8 per sample), with its mean
//! deviation as jitter (1/4 per sample) and the minimum ever seen. A
//! packet not acked within `RTT + max(4 × jitter, MIN_MARGIN)` plus the
//! peer's ack delay is declared lost, once a packet sent after it has
//! been acked: without that evidence the acks may only be late (the
//! return path lost a few in a row), and nothing is declared. An ack that
//! comes after all still counts (a late ack). The loss estimate is a
//! moving average (1/32 per packet) over packets acked or declared lost.
//!
//! **Jumps.** A packet numbered further ahead of the newest received than
//! the ack bits reach (`JUMP_WINDOW`) is refused unless the packet before
//! it was one such too and this one follows it closely: after a long
//! outage the peer's next two packets get through, while one stray or
//! forged number (the session id is no proof, D12) cannot make every real
//! packet after it stale.
//!
//! **The reliable channel.** Messages (at most `MAX_MESSAGE` bytes) are
//! numbered with a `u16` id and cut into slices of `SLICE` bytes, "part k
//! of n". A slice rides in packets until one carrying it is acked. It is
//! sent again when that packet is declared lost or after
//! `RTT + max(min(RTT / 4, 4 × jitter), MIN_MARGIN)` plus the ack delay
//! (the design's 1.25 × RTT, whichever first), resends before new
//! slices. The receiver keeps slices by message, delivers messages
//! strictly in id order, each exactly once, and ignores what it already
//! has.
//!
//! Limits, the same on both sides so a conforming sender never trips the
//! receiver's: the sender's window runs from its oldest message not yet
//! wholly acked to its newest, at most `MAX_IN_FLIGHT` messages and
//! `MAX_WINDOW_BYTES`, and `send_reliable` refuses beyond (the receiver
//! can only hold slices of messages in that window). The receiver
//! accepts ids up to `MAX_IN_FLIGHT` ahead of the next one it delivers
//! and holds at most `MAX_WINDOW_BYTES` in `MAX_HELD_SLICES` slices; a
//! peer beyond that, or one whose slices contradict each other, breaks
//! the protocol, and the link refuses everything after (`broken`).
//!
//! **Pacing.** Slices spend a byte budget (`Config::budget`, default
//! 256 KiB/s, or unlimited), refilled continuously with a burst of 20 ms
//! (at least two datagrams), so a keyframe never crowds out the
//! session's own frames. At most `MAX_SLICE_PACKETS` packets carrying
//! slices are out at once, so every one of them is inside the ack bits of
//! the peer's next ack.
//!
//! **Unreliable frames** (`queue_unreliable`) are the session's
//! latest-wins payloads (snapshots, commands): sent in the next packet,
//! never again. `take_acked` tells the session which of its packets
//! arrived.
//!
//! **Keepalive and timeout.** A packet goes out after `KEEPALIVE_US` with
//! nothing sent; the link has timed out after `TIMEOUT_US` without a
//! valid packet from the peer (`timed_out`), and the session drops it.

use crate::wire::{
    self, Ack, Frame, Frames, HEADER_LEN, Header, MAX_MESSAGE, SLICE, Slice, WireError, frame,
};
use crate::{MAX_DATAGRAM, NetTime};
use std::collections::{BTreeMap, VecDeque};
use std::fmt;

/// The most reliable messages in the sender's window.
pub const MAX_IN_FLIGHT: usize = 256;
/// The most bytes of reliable messages in the sender's window, and held
/// by the receiver.
pub const MAX_WINDOW_BYTES: usize = 2 * MAX_MESSAGE;
/// The most slices the receiver holds (the window's bytes in whole
/// slices, plus a last short slice per message).
pub const MAX_HELD_SLICES: usize = MAX_WINDOW_BYTES / SLICE + MAX_IN_FLIGHT;
/// The default byte budget for reliable slices, bytes per second.
pub const DEFAULT_BUDGET: u64 = 256 * 1024;
/// The longest a link stays silent before it sends a keepalive.
pub const KEEPALIVE_US: u64 = 100_000;
/// The longest a link waits for a valid packet before it has timed out.
pub const TIMEOUT_US: u64 = 5_000_000;
/// The default longest a link holds an ack for reliable traffic.
pub const DEFAULT_ACK_DELAY_US: u64 = 5_000;
/// The default longest a link holds an ack when only unreliable traffic
/// arrived, allowing ACKs to piggyback on outgoing snapshots or inputs.
pub const DEFAULT_UNRELIABLE_ACK_DELAY_US: u64 = 50_000;
/// The least margin over RTT before a packet is declared lost or its
/// slices are sent again.
pub const MIN_MARGIN_US: u64 = 5_000;
/// The RTT assumed before the first sample.
pub const INITIAL_RTT_US: u64 = 100_000;
/// The most packets carrying slices that are neither acked nor given up
/// on (one fewer than an ack's reach of 65 packets).
pub const MAX_SLICE_PACKETS: usize = 64;
/// How far ahead of the newest packet received a number is taken without
/// a second packet to confirm it: the ack bits' reach.
pub const JUMP_WINDOW: u32 = 64;
/// Sent-packet records kept; a packet this many sends old that is still
/// unacked is declared lost.
const SENT_RING: usize = 1024;
/// Newly acked packet numbers kept for `take_acked`; older ones are
/// forgotten if the session does not take them.
const ACKED_KEEP: usize = 1024;
/// A second, the longest refill the budget counts at once.
const SECOND_US: u64 = 1_000_000;

/// The shortest window in which the rate is judged (`Rate`), and the fewest
/// packets with reliable data in one.
const RATE_WINDOW_US: u64 = 200_000;
const RATE_PACKETS: u64 = 32;
/// This much more loss than the path's own lowers the rate, in millionths,
/// and the most that counts as the path's own.
const RATE_LOSS: u64 = 250_000;
const MAX_OWN_LOSS: u64 = 500_000;
/// The rate is raised only while no more than this is lost beside the path's
/// own loss.
const RATE_CALM_LOSS: u64 = 50_000;
/// How long the rate stays after it was lowered.
const RATE_REST_US: u64 = SECOND_US;
/// A smoothed round trip this much above the smallest one lowers the rate.
const RATE_DELAY_US: u64 = 75_000;
/// The lowest rate after lost data, in bytes per second.
pub const MIN_RATE: u64 = 16 * 1024;
/// The lowest rate after a longer round trip, in bytes per second.
pub const MIN_DELAY_RATE: u64 = 64 * 1024;

/// How a link paces and acks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Config {
    /// Bytes per second of reliable slices; `None` is unlimited (loopback).
    pub budget: Option<u64>,
    /// The longest an owed ack for reliable traffic waits for a packet to
    /// ride in. Both sides should use the same: a sender allows the peer
    /// this much before resending.
    pub max_ack_delay_us: u64,
    /// The longest an owed ack for unreliable-only traffic waits to
    /// piggyback on an outgoing packet.
    pub unreliable_ack_delay_us: u64,
}

impl Default for Config {
    fn default() -> Config {
        Config {
            budget: Some(DEFAULT_BUDGET),
            max_ack_delay_us: DEFAULT_ACK_DELAY_US,
            unreliable_ack_delay_us: DEFAULT_UNRELIABLE_ACK_DELAY_US,
        }
    }
}

impl Config {
    /// In-process: no budget.
    pub fn loopback() -> Config {
        Config {
            budget: None,
            ..Config::default()
        }
    }
}

/// Why a datagram was not taken, or a message not queued.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkError {
    /// Bytes that do not decode.
    Wire(WireError),
    /// Another session's packet (dropped silently).
    Session { got: u64 },
    /// A packet received before (counted, dropped).
    Duplicate,
    /// A packet older than the ack bits reach: whether it is a duplicate
    /// cannot be told, so it is dropped.
    Stale,
    /// A packet numbered further ahead of the newest than the ack bits
    /// reach, not (yet) confirmed by a second one close after it: a stray
    /// or forged number would otherwise make every real packet stale.
    Jump,
    /// The peer broke the protocol (the reason); the link takes nothing
    /// more.
    Broken(&'static str),
    /// A message over `MAX_MESSAGE`, or an unreliable frame that does not
    /// fit a packet.
    TooLarge { len: usize },
    /// The sender's window is full (`MAX_IN_FLIGHT` or
    /// `MAX_WINDOW_BYTES`): try again once earlier messages are acked.
    WindowFull,
    /// `frame::RELIABLE` is the link's own frame type.
    FrameType,
}

impl From<WireError> for LinkError {
    fn from(error: WireError) -> LinkError {
        LinkError::Wire(error)
    }
}

impl fmt::Display for LinkError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LinkError::Wire(error) => write!(f, "{error}"),
            LinkError::Session { got } => write!(f, "packet of another session ({got:016x})"),
            LinkError::Duplicate => write!(f, "duplicate packet"),
            LinkError::Stale => write!(f, "packet older than the ack window"),
            LinkError::Jump => write!(f, "packet number far ahead, unconfirmed"),
            LinkError::Broken(reason) => write!(f, "the peer broke the protocol: {reason}"),
            LinkError::TooLarge { len } => write!(f, "{len} bytes do not fit"),
            LinkError::WindowFull => write!(f, "the reliable window is full"),
            LinkError::FrameType => write!(f, "the reliable frame type is the link's"),
        }
    }
}

impl std::error::Error for LinkError {}

/// A link's measures and counts.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Stats {
    /// Smoothed round trip, microseconds.
    pub rtt_us: u64,
    /// The smallest round trip sampled (0 before the first sample).
    pub rtt_min_us: u64,
    /// Mean deviation of the round trip, microseconds.
    pub jitter_us: u64,
    /// Recent loss, parts per million of packets resolved.
    pub loss_ppm: u64,
    /// Round trips sampled.
    pub rtt_samples: u64,
    /// Packets sent, keepalives and acks included.
    pub packets_sent: u64,
    /// Valid packets taken (duplicates and stale ones not).
    pub packets_received: u64,
    pub bytes_sent: u64,
    pub bytes_received: u64,
    /// Packets received twice.
    pub duplicates: u64,
    /// Packets too old to place.
    pub stale: u64,
    /// Packets numbered far ahead and refused until a second confirmed the
    /// jump.
    pub jumps: u64,
    /// Our packets declared lost.
    pub declared_lost: u64,
    /// Our packets acked after they were declared lost.
    pub late_acks: u64,
    /// Slices sent, first times and resends.
    pub slices_sent: u64,
    /// Bytes of message data in those slices.
    pub slice_bytes_sent: u64,
    /// Slices sent again.
    pub resends: u64,
    /// Slices received that were already held or delivered.
    pub duplicate_slices: u64,
    /// Reliable messages queued by `send_reliable`.
    pub messages_sent: u64,
    /// The peer's reliable messages delivered, and their bytes.
    pub messages_delivered: u64,
    pub message_bytes_delivered: u64,
}

/// A packet taken by `receive`: its number and the frames that are the
/// session's (every frame but the link's own reliable slices).
#[derive(Debug, Clone, Copy)]
pub struct Received<'a> {
    pub seq: u16,
    body: &'a [u8],
}

impl<'a> Received<'a> {
    /// The session's frames, in packet order. The packet was checked
    /// whole before it was taken, so none is malformed.
    pub fn frames(&self) -> impl Iterator<Item = Frame<'a>> + use<'a> {
        Frames::new(self.body)
            .map_while(Result::ok)
            .filter(|frame| frame.kind != frame::RELIABLE)
    }
}

/// A slice of one of our messages: message id and part.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct SliceRef {
    id: u16,
    part: u32,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum SentState {
    #[default]
    Empty,
    InFlight,
    Acked,
    Lost,
}

/// A packet we sent, kept until it is acked or declared lost (and a
/// while after, so a late ack still counts).
#[derive(Debug, Clone, Default)]
struct Sent {
    seq: u16,
    at: NetTime,
    state: SentState,
    /// Its slices were queued to be sent again.
    requeued: bool,
    /// It counts toward `MAX_SLICE_PACKETS`.
    holds_slot: bool,
    /// The bytes of its reliable frames, and the window of `Rate` that they
    /// count in.
    frame_bytes: u32,
    window: u32,
    slices: Vec<SliceRef>,
}

#[derive(Debug, Clone, Copy, Default)]
struct PartState {
    acked: bool,
    /// Waiting in the resend queue.
    queued: bool,
    /// The packet that last carried it.
    last_seq: Option<u16>,
}

/// One of our reliable messages in the window.
#[derive(Debug)]
struct Outgoing {
    data: Vec<u8>,
    parts: Vec<PartState>,
    acked: u32,
}

impl Outgoing {
    fn count(&self) -> u32 {
        self.parts.len() as u32
    }

    fn slice(&self, id: u16, part: u32) -> Slice<'_> {
        let start = part as usize * SLICE;
        Slice {
            id,
            part,
            count: self.count(),
            data: &self.data[start..start + self.part_len(part)],
        }
    }

    /// The bytes of slice `part`: `SLICE` in all but the last.
    fn part_len(&self, part: u32) -> usize {
        (self.data.len() - part as usize * SLICE).min(SLICE)
    }
}

/// A message being reassembled.
#[derive(Debug)]
struct Incoming {
    count: u32,
    parts: BTreeMap<u32, Vec<u8>>,
}

const RTT_BUCKETS: usize = 6;
const RTT_BUCKET_US: u64 = 5_000_000;

/// The round-trip estimator, in TCP's scaled integers, plus a 30 s
/// sliding-window minimum across six 5 s buckets.
#[derive(Debug, Clone, Copy)]
struct Rtt {
    /// Smoothed RTT × 8.
    srtt8: u64,
    /// Mean deviation × 4.
    jitter4: u64,
    buckets: [Option<u64>; RTT_BUCKETS],
    bucket_start: NetTime,
    cursor: usize,
    min: u64,
    samples: u64,
}

impl Rtt {
    fn new(now: NetTime) -> Rtt {
        Rtt {
            srtt8: INITIAL_RTT_US * 8,
            jitter4: INITIAL_RTT_US / 2 * 4,
            buckets: [None; RTT_BUCKETS],
            bucket_start: now,
            cursor: 0,
            min: 0,
            samples: 0,
        }
    }

    fn srtt(&self) -> u64 {
        self.srtt8 / 8
    }

    fn jitter(&self) -> u64 {
        self.jitter4 / 4
    }

    fn advance(&mut self, now: NetTime) {
        if self.samples == 0 {
            self.bucket_start = now;
            return;
        }
        let elapsed = now.since(self.bucket_start);
        let steps = (elapsed / RTT_BUCKET_US) as usize;
        if steps == 0 {
            return;
        }
        if steps >= RTT_BUCKETS {
            self.buckets = [None; RTT_BUCKETS];
            self.cursor = 0;
            self.bucket_start = now;
            self.min = 0;
            return;
        }
        for _ in 0..steps {
            self.cursor = (self.cursor + 1) % RTT_BUCKETS;
            self.buckets[self.cursor] = None;
        }
        self.bucket_start = self.bucket_start.plus(steps as u64 * RTT_BUCKET_US);
        self.min = self.buckets.iter().flatten().copied().min().unwrap_or(0);
    }

    fn sample(&mut self, now: NetTime, rtt: u64) {
        self.advance(now);
        if self.samples == 0 {
            self.srtt8 = rtt * 8;
            self.jitter4 = rtt / 2 * 4;
        } else {
            let deviation = rtt.abs_diff(self.srtt());
            self.jitter4 = self.jitter4 - self.jitter4 / 4 + deviation;
            self.srtt8 = self.srtt8 - self.srtt8 / 8 + rtt;
        }
        self.buckets[self.cursor] =
            Some(self.buckets[self.cursor].map_or(rtt, |prev| prev.min(rtt)));
        self.min = self.buckets.iter().flatten().copied().min().unwrap_or(0);
        self.samples += 1;
    }
}

/// The byte budget for slices: a continuous refill with a small burst.
#[derive(Debug, Clone, Copy)]
struct Budget {
    /// Bytes per second; `None` is unlimited.
    rate: Option<u64>,
    /// Credit in millionths of a byte; sending may take it below zero.
    credit: i64,
    at: NetTime,
}

impl Budget {
    fn new(rate: Option<u64>, now: NetTime) -> Budget {
        let mut budget = Budget {
            rate: rate.map(|rate| rate.max(1)),
            credit: 0,
            at: now,
        };
        budget.credit = budget.cap();
        budget
    }

    /// The burst: 20 ms of the rate, at least two datagrams.
    fn cap(&self) -> i64 {
        let bytes = self
            .rate
            .map_or(0, |rate| (rate / 50).max(2 * MAX_DATAGRAM as u64));
        (bytes as i64).saturating_mul(1_000_000)
    }

    fn refill(&mut self, now: NetTime) {
        if let Some(rate) = self.rate {
            let elapsed = now.since(self.at).min(SECOND_US);
            let gained = (elapsed as i64).saturating_mul(rate as i64);
            self.credit = self.credit.saturating_add(gained).min(self.cap());
        }
        self.at = self.at.max(now);
    }

    fn open(&self) -> bool {
        self.rate.is_none() || self.credit > 0
    }

    fn spend(&mut self, bytes: usize) {
        if self.rate.is_some() {
            self.credit -= bytes as i64 * 1_000_000;
        }
    }

    /// When the budget opens again.
    fn opens_at(&self) -> NetTime {
        match self.rate {
            Some(rate) if self.credit <= 0 => {
                let wait = (self.credit.unsigned_abs()).div_ceil(rate) + 1;
                self.at.plus(wait)
            }
            _ => self.at,
        }
    }
}

/// Finds the rate that the path to the peer can take. The configured rate is
/// the first one and the highest one.
///
/// While reliable data waits without a break, the packets are counted in
/// windows by when they were sent. A window is judged when the peer has
/// confirmed a packet sent clearly after it. A slice that was sent twice
/// without need then counts as arrived, and packets that are only late do not
/// count as lost.
///
/// Two windows with much loss, or one with a much longer round trip, lower the
/// rate to a little less than what arrived. The rate then rests, so that the queue
/// that filled on the path can drain. The loss during the rest is the path's
/// own: it does not depend on the rate. When the path's own loss explains the
/// windows that lowered the rate, the old rate comes back.
///
/// A window from which nothing arrived says nothing about the rate. The link was
/// interrupted, or the peer stood still.
///
/// A calm window raises the rate a little. While the rate is below one that a
/// calm window has shown to arrive, a calm window doubles it, so a player whose
/// link was interrupted soon has the old rate again. If that rate fails again,
/// the path has changed, and the rate is raised a little at a time.
#[derive(Debug)]
struct Rate {
    /// The configured rate, in bytes per second.
    most: u64,
    /// The window that packets are counted in now, and those that wait for
    /// the peer's confirmations.
    open: Option<RateWindow>,
    closed: VecDeque<RateWindow>,
    next_window: u32,
    /// The lowest smoothed round trip since the delay rule last lowered the
    /// rate. The rule applies again only when the round trip has risen above
    /// it, so a path that became longer lowers the rate once.
    settled_rtt: u64,
    /// The path's own loss, in millionths.
    own_loss: u64,
    /// The last window, when it lost much.
    lossy: Option<RateWindow>,
    rest: Option<Rest>,
    /// The highest rate that a calm window has shown to arrive, and whether the
    /// rate was lowered since.
    proven: u64,
    failed: bool,
}

/// The reliable data of the packets sent in one stretch of time, in bytes of
/// frames, as the rate counts them.
#[derive(Debug, Clone, Copy, Default)]
struct RateWindow {
    id: u32,
    from: NetTime,
    until: NetTime,
    packets: u64,
    sent: u64,
    arrived: u64,
    /// When the first and the last of them were confirmed.
    confirmed: Option<(NetTime, NetTime)>,
}

impl RateWindow {
    /// The rate after this window: a little less than what arrived in a
    /// second.
    fn lowered(&self, least: u64) -> u64 {
        let arriving = self.confirmed.map_or(0, |(first, last)| last.since(first));
        let time = self.until.since(self.from).max(arriving).max(1);
        (self.arrived * SECOND_US / time * 9 / 10).max(least)
    }

    /// This window and the one after it.
    fn with(&self, next: &RateWindow) -> RateWindow {
        RateWindow {
            until: next.until,
            packets: self.packets + next.packets,
            sent: self.sent + next.sent,
            arrived: self.arrived + next.arrived,
            confirmed: match (self.confirmed, next.confirmed) {
                (Some((first, _)), Some((_, last))) => Some((first, last)),
                (one, other) => one.or(other),
            },
            ..*self
        }
    }

    /// The part that did not arrive, in millionths.
    fn loss(&self) -> u64 {
        (self.sent - self.arrived) * 1_000_000 / self.sent.max(1)
    }
}

/// The time after the rate was lowered.
#[derive(Debug, Clone, Copy)]
struct Rest {
    until: NetTime,
    /// All the windows of the rest.
    total: RateWindow,
    /// The rate before, and the loss that lowered it.
    before: Option<(u64, u64)>,
}

impl Rate {
    fn new(most: u64) -> Rate {
        Rate {
            most,
            open: None,
            closed: VecDeque::new(),
            next_window: 1,
            settled_rtt: u64::MAX,
            own_loss: 0,
            lossy: None,
            rest: None,
            proven: 0,
            failed: false,
        }
    }

    /// Starts the windows again: the link did not use its rate, or it has a
    /// new one.
    fn restart(&mut self) {
        self.open = None;
        self.closed.clear();
        self.lossy = None;
    }

    /// A packet with `bytes` of reliable frames goes out at `now`. Returns
    /// the window it counts in.
    fn sent(&mut self, now: NetTime, bytes: u64, rtt: u64) -> u32 {
        if let Some(open) = &self.open
            && open.packets >= RATE_PACKETS
            && now.since(open.from) >= rtt.max(RATE_WINDOW_US)
        {
            self.closed.push_back(RateWindow {
                until: now,
                ..*open
            });
            self.open = None;
        }
        let next = &mut self.next_window;
        let open = self.open.get_or_insert_with(|| {
            *next += 1;
            RateWindow {
                id: *next,
                from: now,
                ..RateWindow::default()
            }
        });
        open.packets += 1;
        open.sent += bytes;
        open.id
    }

    /// The peer confirmed a packet with `bytes` that counts in `window`.
    fn arrived(&mut self, now: NetTime, window: u32, bytes: u64) {
        let mut windows = self.closed.iter_mut().chain(&mut self.open);
        if let Some(window) = windows.find(|open| open.id == window) {
            window.arrived += bytes;
            window.confirmed = Some((window.confirmed.map_or(now, |(first, _)| first), now));
        }
    }

    /// The rate that follows `rate` at `now`, when the peer has confirmed a
    /// packet sent at `confirmed`, clearly after the oldest closed window.
    /// `rtt` is the smoothed round trip and `least_rtt` the smallest one.
    fn judge(
        &mut self,
        now: NetTime,
        rate: u64,
        confirmed: NetTime,
        rtt: u64,
        least_rtt: u64,
    ) -> Option<u64> {
        self.settled_rtt = self.settled_rtt.min(rtt);
        let mut window = *self.closed.front()?;
        if window.until > confirmed {
            return None;
        }
        self.closed.pop_front();
        if window.arrived == 0 {
            self.lossy = None;
            return None;
        }
        if let Some(rest) = &mut self.rest {
            rest.total = rest.total.with(&window);
            if window.until < rest.until {
                return None;
            }
            self.own_loss = rest.total.loss().min(MAX_OWN_LOSS);
            let before = rest.before;
            self.rest = None;
            return match before {
                Some((rate, loss)) if loss <= self.own_loss + RATE_LOSS => {
                    self.restart();
                    Some(rate)
                }
                _ => None,
            };
        }
        self.own_loss -= self.own_loss / 256;
        let loss = window.loss();
        let much = self.own_loss + RATE_LOSS;
        let lossy = self.lossy.take();
        let (least, before) = if loss > much {
            let Some(first) = lossy else {
                self.lossy = Some(window);
                return None;
            };
            window = first.with(&window);
            if self.failed {
                self.proven = 0;
            }
            self.failed = true;
            (MIN_RATE, Some((rate, window.loss())))
        } else if rtt > self.settled_rtt.max(least_rtt) + RATE_DELAY_US {
            self.settled_rtt = rtt;
            (MIN_DELAY_RATE, None)
        } else {
            if loss > self.own_loss + RATE_CALM_LOSS {
                return None;
            }
            if rate < self.proven {
                return Some((rate * 2).min(self.proven));
            }
            self.proven = rate;
            self.failed = false;
            return (rate < self.most).then(|| (rate * 103 / 100).min(self.most));
        };
        self.rest = Some(Rest {
            until: now.plus(RATE_REST_US),
            total: RateWindow::default(),
            before,
        });
        self.restart();
        Some(window.lowered(least).min(rate))
    }
}

/// Which of the peer's packets we have: the newest and 64 bits behind it.
#[derive(Debug, Clone, Copy)]
struct Received64 {
    newest: Option<u16>,
    bits: u64,
    newest_at: NetTime,
}

/// Where a packet number falls against what was received.
enum Arrival {
    /// Newer than the newest, by this much.
    Newer(u32),
    /// Older than the newest and not seen: its bit.
    Older(u32),
    Duplicate,
    Stale,
}

impl Received64 {
    fn place(&self, seq: u16) -> Arrival {
        let Some(newest) = self.newest else {
            return Arrival::Newer(0);
        };
        let ahead = i32::from(seq.wrapping_sub(newest) as i16);
        match ahead {
            1.. => Arrival::Newer(ahead as u32),
            0 => Arrival::Duplicate,
            _ => {
                let bit = (-ahead - 1) as u32;
                if bit >= 64 {
                    Arrival::Stale
                } else if self.bits & (1u64 << bit) != 0 {
                    Arrival::Duplicate
                } else {
                    Arrival::Older(bit)
                }
            }
        }
    }

    fn record(&mut self, seq: u16, arrival: &Arrival, now: NetTime) {
        match *arrival {
            Arrival::Newer(ahead) => {
                self.bits = match (self.newest, ahead) {
                    (None, _) | (_, 65..) => 0,
                    (Some(_), 64) => 1u64 << 63,
                    (Some(_), _) => (self.bits << ahead) | (1u64 << (ahead - 1)),
                };
                self.newest = Some(seq);
                self.newest_at = now;
            }
            Arrival::Older(bit) => self.bits |= 1u64 << bit,
            Arrival::Duplicate | Arrival::Stale => {}
        }
    }

    fn ack(&self, now: NetTime) -> Option<Ack> {
        let seq = self.newest?;
        Some(Ack {
            seq,
            bits: self.bits,
            delay: (now.since(self.newest_at) / 100).min(u64::from(u16::MAX)) as u16,
        })
    }
}

/// One peer's connection state (see the module docs).
pub struct Link {
    session: u64,
    config: Config,
    /// The peer runs in this process (`in_process`): its silence is a stall
    /// of this process, so the link does not time out.
    in_process: bool,
    next_seq: u16,
    sent: Vec<Sent>,
    /// The oldest packet number that may still be in flight.
    oldest: u16,
    slice_packets: usize,
    /// The newest of our packets acked so far.
    newest_acked: Option<u16>,
    /// When that packet was sent.
    newest_acked_at: NetTime,
    /// How long ago the peer sent its last packet at most (`age_us`).
    age_us: Option<u64>,
    received: Received64,
    ack_due_at: Option<NetTime>,
    last_sent: NetTime,
    last_received: NetTime,
    rtt: Rtt,
    loss_ppm: u64,
    budget: Budget,
    /// Changes the budget's rate to what the path can take; `None` for a
    /// link without a rate.
    rate: Option<Rate>,

    /// Encoded unreliable frames waiting for the next packet, and their
    /// lengths.
    unreliable: Vec<u8>,
    unreliable_lens: VecDeque<usize>,

    next_id: u16,
    /// Our messages from the oldest not wholly acked; the front's id is
    /// `next_id - window.len()`.
    window: VecDeque<Outgoing>,
    window_bytes: usize,
    /// The next slice never sent (id, part); id `next_id` means none.
    fresh: SliceRef,
    resend: VecDeque<SliceRef>,

    /// The next message id to deliver.
    deliver_id: u16,
    /// Messages being reassembled, by id from `deliver_id`.
    incoming: VecDeque<Option<Incoming>>,
    held_bytes: usize,
    held_slices: usize,
    delivered: VecDeque<Vec<u8>>,
    /// Bytes of all our messages so far, and of those the peer has acked,
    /// each byte counted once.
    queued_bytes: u64,
    acked_bytes: u64,

    acked: VecDeque<u16>,
    broken: Option<&'static str>,
    /// A packet number far ahead, waiting for a second to confirm it.
    jump: Option<u16>,
    stats: Stats,
}

impl Link {
    /// A link for `session` with the default config, created at `now`.
    pub fn new(session: u64, now: NetTime) -> Link {
        Link::with_config(session, now, Config::default())
    }

    /// A link for `session` with `config`, created at `now`.
    pub fn with_config(session: u64, now: NetTime, config: Config) -> Link {
        Link {
            session,
            config,
            next_seq: 0,
            sent: vec![Sent::default(); SENT_RING],
            oldest: 0,
            slice_packets: 0,
            newest_acked: None,
            newest_acked_at: now,
            age_us: None,
            received: Received64 {
                newest: None,
                bits: 0,
                newest_at: now,
            },
            ack_due_at: None,
            last_sent: now,
            last_received: now,
            in_process: false,
            rtt: Rtt::new(now),
            loss_ppm: 0,
            budget: Budget::new(config.budget, now),
            rate: config.budget.map(Rate::new),
            unreliable: Vec::new(),
            unreliable_lens: VecDeque::new(),
            next_id: 0,
            window: VecDeque::new(),
            window_bytes: 0,
            fresh: SliceRef { id: 0, part: 0 },
            resend: VecDeque::new(),
            deliver_id: 0,
            incoming: VecDeque::new(),
            held_bytes: 0,
            held_slices: 0,
            delivered: VecDeque::new(),
            queued_bytes: 0,
            acked_bytes: 0,
            acked: VecDeque::new(),
            broken: None,
            jump: None,
            stats: Stats::default(),
        }
    }

    /// The session id every packet carries.
    pub fn session(&self) -> u64 {
        self.session
    }

    /// How this link paces and acks.
    pub fn config(&self) -> Config {
        self.config
    }

    /// The measures and counts so far.
    pub fn stats(&self) -> Stats {
        Stats {
            rtt_us: self.rtt.srtt(),
            rtt_min_us: self.rtt.min,
            jitter_us: self.rtt.jitter(),
            loss_ppm: self.loss_ppm,
            rtt_samples: self.rtt.samples,
            ..self.stats
        }
    }

    /// Why the peer broke the protocol, once it has.
    pub fn broken(&self) -> Option<&'static str> {
        self.broken
    }

    /// How long since the peer's last packet was taken (or the link was
    /// made).
    pub fn quiet_us(&self, now: NetTime) -> u64 {
        now.since(self.last_received)
    }

    /// How long ago the peer sent the packet taken last, at most: the time
    /// since our newest packet that it had then, without the time that it had
    /// it. The clocks of the two sides do not matter. `None` when the packet
    /// does not tell (it came after a newer one, or the peer has none of ours).
    pub fn age_us(&self) -> Option<u64> {
        self.age_us
    }

    /// The peer has said nothing for longer than `most_us`. One in this process
    /// is never silent: it only waits for the same PC.
    pub fn is_silent(&self, now: NetTime, most_us: u64) -> bool {
        !self.in_process && self.quiet_us(now) > most_us
    }

    /// No valid packet from the peer for `TIMEOUT_US` (never for one in
    /// this process).
    pub fn timed_out(&self, now: NetTime) -> bool {
        !self.in_process && now.since(self.last_received) >= TIMEOUT_US
    }

    /// The peer is in this process (a host's own player over a loopback):
    /// both sides stop together when the process stalls (a long frame, a
    /// pipeline warm-up), so silence never means it is gone; it ends only
    /// by leaving or breaking the protocol, and its reliable channel has no
    /// byte budget.
    pub fn set_in_process(&mut self) {
        self.in_process = true;
        self.config.budget = None;
        self.budget.rate = None;
        self.rate = None;
    }

    /// The rate of the reliable channel now, in bytes per second; `None` is
    /// unlimited.
    pub fn rate(&self) -> Option<u64> {
        self.budget.rate
    }

    /// Our messages not yet wholly acked (with those before them).
    pub fn reliable_in_flight(&self) -> usize {
        self.window.len()
    }

    /// Bytes of our messages in the window.
    pub fn window_bytes(&self) -> usize {
        self.window_bytes
    }

    /// Bytes of our messages the peer has acked since the link was made,
    /// each byte counted once. The count grows as long as the reliable
    /// channel moves.
    pub fn acked_bytes(&self) -> u64 {
        self.acked_bytes
    }

    /// Bytes of our messages the peer has not acked.
    pub fn unacked_bytes(&self) -> usize {
        (self.queued_bytes - self.acked_bytes) as usize
    }

    /// Bytes of messages the link sends in one round trip at its rate.
    pub fn round_trip_bytes(&self) -> usize {
        let Some(rate) = self.budget.rate else {
            return usize::MAX;
        };
        let rtt = if self.rtt.samples == 0 {
            INITIAL_RTT_US
        } else {
            self.rtt.srtt()
        };
        usize::try_from(rate.saturating_mul(rtt) / SECOND_US).unwrap_or(usize::MAX)
    }

    /// Whether the peer has not yet acked all of our message `id` and of
    /// those before it (`send_reliable`).
    pub fn awaits_ack(&self, id: u16) -> bool {
        self.index(id).is_some()
    }

    /// Whether the window has room for a message of `len` bytes now.
    pub fn has_room(&self, len: usize) -> bool {
        self.window.len() < MAX_IN_FLIGHT && self.window_bytes + len <= MAX_WINDOW_BYTES
    }

    /// Bytes of the peer's messages held for reassembly.
    pub fn held_bytes(&self) -> usize {
        self.held_bytes
    }

    // -----------------------------------------------------------------
    // Sending.

    /// Queues a reliable message; it is delivered to the peer in order,
    /// exactly once. Returns its id.
    pub fn send_reliable(&mut self, data: &[u8]) -> Result<u16, LinkError> {
        if data.len() > MAX_MESSAGE {
            return Err(LinkError::TooLarge { len: data.len() });
        }
        if !self.has_room(data.len()) {
            return Err(LinkError::WindowFull);
        }
        let count = data.len().div_ceil(SLICE).max(1);
        self.window.push_back(Outgoing {
            data: data.to_vec(),
            parts: vec![PartState::default(); count],
            acked: 0,
        });
        self.window_bytes += data.len();
        self.queued_bytes += data.len() as u64;
        let id = self.next_id;
        self.next_id = self.next_id.wrapping_add(1);
        self.stats.messages_sent += 1;
        Ok(id)
    }

    /// Queues a latest-wins frame of the session's (`frame::SNAPSHOT`,
    /// `frame::COMMANDS`, …) for the next packet. It is never sent again.
    pub fn queue_unreliable(&mut self, kind: u8, payload: &[u8]) -> Result<(), LinkError> {
        if kind == frame::RELIABLE {
            return Err(LinkError::FrameType);
        }
        let len = wire::frame_len(payload.len());
        if HEADER_LEN + len > MAX_DATAGRAM {
            return Err(LinkError::TooLarge { len });
        }
        wire::put_frame(&mut self.unreliable, kind, payload);
        self.unreliable_lens.push_back(len);
        Ok(())
    }

    /// The next packet to send at `now`, if one is due. Call until `None`.
    pub fn poll_transmit(&mut self, now: NetTime) -> Option<Vec<u8>> {
        let mut out = Vec::new();
        self.poll_transmit_into(now, &mut out).then_some(out)
    }

    /// `poll_transmit` into a buffer the caller reuses: `out` is cleared
    /// and, if a packet is due, filled with it (and `true` returned).
    pub fn poll_transmit_into(&mut self, now: NetTime, out: &mut Vec<u8>) -> bool {
        out.clear();
        if self.broken.is_some() {
            return false;
        }
        self.expire(now);
        self.budget.refill(now);
        self.prune_resend();
        let ack_due = self.ack_due_at.is_some_and(|due| now >= due);
        let keepalive_due = now.since(self.last_sent) >= KEEPALIVE_US;
        let due =
            !self.unreliable_lens.is_empty() || self.slices_ready() || ack_due || keepalive_due;
        if !due {
            return false;
        }
        self.build(now, out);
        self.prune_resend();
        if self.next_slice().is_none()
            && let Some(rate) = &mut self.rate
        {
            rate.restart();
        }
        true
    }

    /// Whether a slice may go now: one waiting, budget, a packet slot.
    fn slices_ready(&self) -> bool {
        self.next_slice().is_some() && self.budget.open() && self.slice_packets < MAX_SLICE_PACKETS
    }

    /// The slice to send next: resends first, then the first never sent.
    fn next_slice(&self) -> Option<SliceRef> {
        if let Some(&slice) = self.resend.front() {
            return Some(slice);
        }
        let index = self.index(self.fresh.id)?;
        (self.fresh.part < self.window[index].count()).then_some(self.fresh)
    }

    /// Where message `id` is in the window.
    fn index(&self, id: u16) -> Option<usize> {
        let front = self.next_id.wrapping_sub(self.window.len() as u16);
        let index = id.wrapping_sub(front) as usize;
        (index < self.window.len()).then_some(index)
    }

    fn part(&mut self, slice: SliceRef) -> Option<&mut PartState> {
        let index = self.index(slice.id)?;
        self.window[index].parts.get_mut(slice.part as usize)
    }

    /// Drops resend entries that no longer need sending (acked since, or
    /// their message retired), so the queue's front is live.
    fn prune_resend(&mut self) {
        while let Some(&slice) = self.resend.front() {
            match self.part(slice) {
                Some(part) if !part.acked => break,
                Some(part) => part.queued = false,
                None => {}
            }
            self.resend.pop_front();
        }
    }

    fn build(&mut self, now: NetTime, out: &mut Vec<u8>) {
        let seq = self.next_seq;
        self.next_seq = seq.wrapping_add(1);
        let slot = seq as usize % SENT_RING;
        if self.sent[slot].state == SentState::InFlight {
            let old = self.sent[slot].seq;
            self.declare_lost(old);
        }
        let header = Header {
            session: self.session,
            seq,
            ack: self.received.ack(now),
        };
        header.encode(out);

        let mut taken = 0;
        while let Some(&len) = self.unreliable_lens.front() {
            if out.len() + len > MAX_DATAGRAM {
                break;
            }
            out.extend_from_slice(&self.unreliable[taken..taken + len]);
            taken += len;
            self.unreliable_lens.pop_front();
        }
        self.unreliable.drain(..taken);

        let mut slices = std::mem::take(&mut self.sent[slot].slices);
        slices.clear();
        let mut frame_bytes = 0;
        if self.slice_packets < MAX_SLICE_PACKETS {
            frame_bytes = self.put_slices(seq, out, &mut slices);
        }
        let holds_slot = !slices.is_empty();
        let rtt = self.rtt.srtt();
        let window = match &mut self.rate {
            Some(rate) if holds_slot => rate.sent(now, frame_bytes.into(), rtt),
            _ => 0,
        };
        self.slice_packets += usize::from(holds_slot);
        self.sent[slot] = Sent {
            seq,
            at: now,
            state: SentState::InFlight,
            requeued: false,
            holds_slot,
            frame_bytes,
            window,
            slices,
        };
        self.stats.packets_sent += 1;
        self.stats.bytes_sent += out.len() as u64;
        self.last_sent = now;
        self.ack_due_at = None;
    }

    /// Fills the rest of the packet with slices, within the budget. Returns
    /// the bytes of their frames.
    fn put_slices(&mut self, seq: u16, out: &mut Vec<u8>, carried: &mut Vec<SliceRef>) -> u32 {
        let mut frame_bytes = 0;
        while self.budget.open() {
            self.prune_resend();
            let Some(next) = self.next_slice() else {
                break;
            };
            let Some(index) = self.index(next.id) else {
                break;
            };
            let slice = self.window[index].slice(next.id, next.part);
            let len = slice.frame_len();
            if out.len() + len > MAX_DATAGRAM {
                break;
            }
            slice.put_frame(out);
            self.stats.slice_bytes_sent += slice.data.len() as u64;
            self.budget.spend(len);
            frame_bytes += len as u32;
            let part = &mut self.window[index].parts[next.part as usize];
            let again = part.last_seq.is_some();
            part.last_seq = Some(seq);
            part.queued = false;
            if again {
                self.resend.pop_front();
                self.stats.resends += 1;
            } else {
                self.fresh = self.advance(self.fresh);
            }
            self.stats.slices_sent += 1;
            carried.push(next);
        }
        frame_bytes
    }

    /// The slice after `slice` in the stream of never-sent slices.
    fn advance(&self, slice: SliceRef) -> SliceRef {
        let count = self
            .index(slice.id)
            .map_or(0, |index| self.window[index].count());
        if slice.part + 1 < count {
            SliceRef {
                part: slice.part + 1,
                ..slice
            }
        } else {
            SliceRef {
                id: slice.id.wrapping_add(1),
                part: 0,
            }
        }
    }

    /// Margins over RTT: `(resend, lost_reliable, lost_unreliable)`, each
    /// with the peer's corresponding ack delay.
    fn timeouts(&self) -> (u64, u64, u64) {
        let srtt = self.rtt.srtt();
        let jitter4 = 4 * self.rtt.jitter();
        let rel_ack = self.config.max_ack_delay_us;
        let unrel_ack = self.config.unreliable_ack_delay_us.max(rel_ack);
        let resend = srtt + (srtt / 4).min(jitter4).max(MIN_MARGIN_US) + rel_ack;
        let lost_rel = srtt + jitter4.max(MIN_MARGIN_US) + rel_ack;
        let lost_unrel = srtt + jitter4.max(MIN_MARGIN_US) + unrel_ack;
        (resend, lost_rel, lost_unrel)
    }

    /// Queues again the slices of packets past their resend time, and
    /// declares lost those past their loss time.
    fn expire(&mut self, now: NetTime) {
        self.rtt.advance(now);
        let (resend, lost_rel, lost_unrel) = self.timeouts();
        let floor = resend.min(lost_rel).min(lost_unrel);
        let mut seq = self.oldest;
        while seq != self.next_seq {
            if let Some(record) = self.in_flight(seq) {
                let age = now.since(record.at);
                if age < floor {
                    break;
                }
                let lost = if record.slices.is_empty() {
                    lost_unrel
                } else {
                    lost_rel
                };
                if age >= lost && self.acked_after(seq) {
                    self.declare_lost(seq);
                } else if !record.requeued && !record.slices.is_empty() {
                    self.requeue(seq);
                }
            }
            seq = seq.wrapping_add(1);
        }
        self.advance_oldest();
    }

    /// Whether a packet sent after `seq` has been acked.
    fn acked_after(&self, seq: u16) -> bool {
        self.newest_acked
            .is_some_and(|newest| newest.wrapping_sub(seq) as i16 > 0)
    }

    fn advance_oldest(&mut self) {
        while self.oldest != self.next_seq && self.in_flight(self.oldest).is_none() {
            self.oldest = self.oldest.wrapping_add(1);
        }
    }

    /// Packet `seq`'s record while it is in flight. Its slot may hold a
    /// newer packet: a packet still in flight when its slot was taken was
    /// declared lost then (`build`), so `seq` is no longer in flight. That
    /// newer packet's record is never read as `seq`'s.
    fn in_flight(&self, seq: u16) -> Option<&Sent> {
        let record = &self.sent[seq as usize % SENT_RING];
        (record.seq == seq && record.state == SentState::InFlight).then_some(record)
    }

    /// Queues packet `seq`'s slices to be sent again, those it was the
    /// last to carry and not acked.
    fn requeue(&mut self, seq: u16) {
        let slot = seq as usize % SENT_RING;
        let slices = std::mem::take(&mut self.sent[slot].slices);
        for &slice in &slices {
            if let Some(part) = self.part(slice)
                && !part.acked
                && !part.queued
                && part.last_seq == Some(seq)
            {
                part.queued = true;
                self.resend.push_back(slice);
            }
        }
        let record = &mut self.sent[slot];
        record.slices = slices;
        record.requeued = true;
        self.release_slot(slot);
    }

    fn release_slot(&mut self, slot: usize) {
        let record = &mut self.sent[slot];
        if record.holds_slot {
            record.holds_slot = false;
            self.slice_packets -= 1;
        }
    }

    fn declare_lost(&mut self, seq: u16) {
        let slot = seq as usize % SENT_RING;
        if !self.sent[slot].requeued {
            self.requeue(seq);
        }
        self.sent[slot].state = SentState::Lost;
        self.stats.declared_lost += 1;
        self.loss_ppm = self.loss_ppm - self.loss_ppm / 32 + 1_000_000 / 32;
    }

    /// When `poll_transmit` next has something to send, or the link times
    /// out. A time at or before now means now.
    pub fn next_deadline(&self) -> Option<NetTime> {
        if self.broken.is_some() {
            return None;
        }
        let mut deadline = if self.in_process {
            NetTime(u64::MAX)
        } else {
            self.last_received.plus(TIMEOUT_US)
        };
        let mut consider = |at: NetTime| deadline = deadline.min(at);
        consider(self.last_sent.plus(KEEPALIVE_US));
        if !self.unreliable_lens.is_empty() {
            consider(NetTime(0));
        }
        if let Some(due) = self.ack_due_at {
            consider(due);
        }
        if self.next_slice().is_some() && self.slice_packets < MAX_SLICE_PACKETS {
            consider(self.budget.opens_at());
        }
        let (resend, lost_rel, lost_unrel) = self.timeouts();
        let mut seq = self.oldest;
        let mut resend_found = false;
        let mut lost_rel_found = false;
        let mut lost_unrel_found = false;
        while seq != self.next_seq && !(resend_found && lost_rel_found && lost_unrel_found) {
            if let Some(record) = self.in_flight(seq) {
                if record.slices.is_empty() {
                    if !lost_unrel_found {
                        if self.acked_after(record.seq) {
                            consider(record.at.plus(lost_unrel));
                        }
                        lost_unrel_found = true;
                    }
                } else {
                    if !lost_rel_found {
                        if self.acked_after(record.seq) {
                            consider(record.at.plus(lost_rel));
                        }
                        lost_rel_found = true;
                    }
                    if !resend_found && !record.requeued {
                        consider(record.at.plus(resend));
                        resend_found = true;
                    }
                }
            }
            seq = seq.wrapping_add(1);
        }
        Some(deadline)
    }

    // -----------------------------------------------------------------
    // Receiving.

    /// Takes a datagram that arrived at `now`. The whole packet is
    /// checked before anything is used; acks and reliable slices are
    /// applied, and the session's frames returned. An error means the
    /// packet was not used (only `Broken` is final).
    pub fn receive<'a>(
        &mut self,
        now: NetTime,
        bytes: &'a [u8],
    ) -> Result<Received<'a>, LinkError> {
        if let Some(reason) = self.broken {
            return Err(LinkError::Broken(reason));
        }
        let (header, body) = Header::decode(bytes)?;
        if header.session != self.session {
            return Err(LinkError::Session {
                got: header.session,
            });
        }
        let mut has_reliable = false;
        for frame in Frames::new(body) {
            let frame = frame?;
            if frame.kind == frame::RELIABLE {
                has_reliable = true;
                Slice::decode(frame.payload)?;
            }
        }
        let arrival = self.received.place(header.seq);
        // Further ahead than the ack bits reach: taken only when a second
        // packet close after it says the peer really is there (a long
        // outage), never on one number alone.
        if let Arrival::Newer(ahead) = arrival
            && ahead > JUMP_WINDOW
        {
            let confirmed = self.jump.is_some_and(|first| {
                let after = header.seq.wrapping_sub(first) as i16;
                after > 0 && after as u32 <= JUMP_WINDOW
            });
            if !confirmed {
                self.jump = Some(header.seq);
                self.stats.jumps += 1;
                return Err(LinkError::Jump);
            }
        }
        self.jump = None;
        match arrival {
            Arrival::Duplicate => {
                self.stats.duplicates += 1;
                return Err(LinkError::Duplicate);
            }
            Arrival::Stale => {
                self.stats.stale += 1;
                return Err(LinkError::Stale);
            }
            Arrival::Newer(_) | Arrival::Older(_) => {}
        }
        self.received.record(header.seq, &arrival, now);
        self.last_received = self.last_received.max(now);
        self.stats.packets_received += 1;
        self.stats.bytes_received += bytes.len() as u64;
        if let Some(ack) = header.ack {
            self.take_acks(now, ack);
        }
        let ack = (header.ack).filter(|ack| self.newest_acked == Some(ack.seq));
        self.age_us = ack.map(|ack| {
            let there_and_back = now.since(self.newest_acked_at);
            there_and_back.saturating_sub(u64::from(ack.delay) * 100)
        });
        if !body.is_empty() {
            let delay = if has_reliable {
                self.config.max_ack_delay_us
            } else {
                self.config.unreliable_ack_delay_us
            };
            let due = now.plus(delay);
            self.ack_due_at = Some(self.ack_due_at.map_or(due, |old| old.min(due)));
        }
        for frame in Frames::new(body).map_while(Result::ok) {
            if frame.kind != frame::RELIABLE {
                continue;
            }
            let Ok(slice) = Slice::decode(frame.payload) else {
                continue;
            };
            if let Err(reason) = self.accept_slice(&slice) {
                self.broken = Some(reason);
                return Err(LinkError::Broken(reason));
            }
        }
        Ok(Received {
            seq: header.seq,
            body,
        })
    }

    fn take_acks(&mut self, now: NetTime, ack: Ack) {
        self.acknowledge(now, ack.seq, Some(ack.delay));
        for bit in 0..64u16 {
            if ack.bits & (1u64 << bit) != 0 {
                self.acknowledge(now, ack.seq.wrapping_sub(bit + 1), None);
            }
        }
        self.advance_oldest();
        self.retire();
        self.judge_rate(now);
    }

    /// Takes the rate that follows from what the peer has confirmed.
    fn judge_rate(&mut self, now: NetTime) {
        let (srtt, margin) = (self.rtt.srtt(), self.rtt.jitter() * 4);
        let confirmed = NetTime(
            self.newest_acked_at
                .0
                .saturating_sub(margin.max(MIN_MARGIN_US)),
        );
        if let (Some(rate), Some(current)) = (&mut self.rate, self.budget.rate)
            && let Some(next) = rate.judge(now, current, confirmed, srtt, self.rtt.min)
        {
            self.budget.rate = Some(next);
        }
    }

    /// Our packet `seq` arrived; `delay` is the peer's ack delay when it
    /// is the newest the peer has (an RTT sample).
    fn acknowledge(&mut self, now: NetTime, seq: u16, delay: Option<u16>) {
        let slot = seq as usize % SENT_RING;
        let record = &self.sent[slot];
        if record.seq != seq || !matches!(record.state, SentState::InFlight | SentState::Lost) {
            return;
        }
        if record.state == SentState::Lost {
            self.stats.late_acks += 1;
        } else {
            self.loss_ppm -= self.loss_ppm / 32;
        }
        if let Some(delay) = delay {
            let rtt = now.since(record.at).saturating_sub(u64::from(delay) * 100);
            self.rtt.sample(now, rtt);
        }
        self.sent[slot].state = SentState::Acked;
        let Sent {
            at: sent_at,
            window,
            frame_bytes,
            ..
        } = self.sent[slot];
        if let Some(rate) = &mut self.rate {
            rate.arrived(now, window, frame_bytes.into());
        }
        if self
            .newest_acked
            .is_none_or(|newest| seq.wrapping_sub(newest) as i16 > 0)
        {
            self.newest_acked = Some(seq);
            self.newest_acked_at = sent_at;
        }
        self.release_slot(slot);
        let slices = std::mem::take(&mut self.sent[slot].slices);
        for &slice in &slices {
            let Some(index) = self.index(slice.id) else {
                continue;
            };
            let message = &mut self.window[index];
            if let Some(part) = message.parts.get_mut(slice.part as usize)
                && !part.acked
            {
                part.acked = true;
                message.acked += 1;
                self.acked_bytes += message.part_len(slice.part) as u64;
            }
        }
        self.sent[slot].slices = slices;
        if self.acked.len() == ACKED_KEEP {
            self.acked.pop_front();
        }
        self.acked.push_back(seq);
    }

    /// Retires wholly acked messages from the window's front.
    fn retire(&mut self) {
        while let Some(front) = self.window.front() {
            if front.acked < front.count() {
                break;
            }
            self.window_bytes -= front.data.len();
            self.window.pop_front();
        }
    }

    /// Stores a slice of the peer's; delivers what it completes. `Err` is
    /// a protocol break.
    fn accept_slice(&mut self, slice: &Slice<'_>) -> Result<(), &'static str> {
        let offset = slice.id.wrapping_sub(self.deliver_id) as usize;
        if offset >= 1 << 15 {
            self.stats.duplicate_slices += 1;
            return Ok(());
        }
        if offset >= MAX_IN_FLIGHT {
            return Err("message id beyond the window");
        }
        if self.incoming.len() <= offset {
            self.incoming.resize_with(offset + 1, || None);
        }
        let message = self.incoming[offset].get_or_insert_with(|| Incoming {
            count: slice.count,
            parts: BTreeMap::new(),
        });
        if message.count != slice.count {
            return Err("a message's slice count changed");
        }
        if message.parts.contains_key(&slice.part) {
            self.stats.duplicate_slices += 1;
            return Ok(());
        }
        if self.held_bytes + slice.data.len() > MAX_WINDOW_BYTES
            || self.held_slices + 1 > MAX_HELD_SLICES
        {
            return Err("more held than the window allows");
        }
        message.parts.insert(slice.part, slice.data.to_vec());
        self.held_bytes += slice.data.len();
        self.held_slices += 1;
        self.deliver();
        Ok(())
    }

    fn deliver(&mut self) {
        while let Some(Some(front)) = self.incoming.front() {
            if front.parts.len() < front.count as usize {
                break;
            }
            let Some(Some(message)) = self.incoming.pop_front() else {
                break;
            };
            let parts = message.parts.len();
            let mut data = Vec::with_capacity(message.parts.values().map(Vec::len).sum());
            for part in message.parts.into_values() {
                data.extend_from_slice(&part);
            }
            self.held_bytes -= data.len();
            self.held_slices -= parts;
            self.stats.messages_delivered += 1;
            self.stats.message_bytes_delivered += data.len() as u64;
            self.delivered.push_back(data);
            self.deliver_id = self.deliver_id.wrapping_add(1);
        }
    }

    /// The peer's reliable messages delivered so far, in order.
    pub fn take_messages(&mut self) -> std::collections::vec_deque::Drain<'_, Vec<u8>> {
        self.delivered.drain(..)
    }

    /// Our packet numbers acked since the last call, in the order the
    /// acks arrived (the session learns which snapshot or commands got
    /// through). At most the last 1024 are kept.
    pub fn take_acked(&mut self) -> std::collections::vec_deque::Drain<'_, u16> {
        self.acked.drain(..)
    }
}
