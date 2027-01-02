//! Baselines: which snapshots each side keeps, so a frame's delta has a
//! baseline both ends hold. The host keeps one ring for every client and a
//! confirmation per client; a client keeps the snapshots it rebuilt.

use std::collections::VecDeque;
use std::sync::Arc;

use sim::Parts;

use super::{
    CellRebuilt, CellState, Check, CodecError, Form, FrameHeader, Rebuilt, SERVER_RING, Stepped,
    encode_frame, rebuild_state, rows::remember,
};

/// A snapshot in a host's ring.
pub trait Sent {
    fn tick(&self) -> u64;
    /// Whether a frame was made of it, so that a client may have it.
    fn was_read(&self) -> bool;
}

impl Sent for Stepped {
    fn tick(&self) -> u64 {
        self.tick
    }

    fn was_read(&self) -> bool {
        self.is_split()
    }
}

/// A host makes a cell's state only for a tick that it sends.
impl Sent for CellState {
    fn tick(&self) -> u64 {
        self.tick
    }

    fn was_read(&self) -> bool {
        true
    }
}

/// A snapshot in a client's ring.
pub trait Held {
    /// What a rebuild from it needs, shared with it.
    type Base;
    fn tick(&self) -> u64;
    fn check(&self) -> Check;
    fn base(&self) -> Self::Base;
}

impl Held for Rebuilt {
    type Base = Arc<Parts>;

    fn tick(&self) -> u64 {
        self.tick
    }

    fn check(&self) -> Check {
        Check::of(&self.snapshot.hash())
    }

    fn base(&self) -> Arc<Parts> {
        self.parts.clone()
    }
}

impl Held for CellRebuilt {
    type Base = CellRebuilt;

    fn tick(&self) -> u64 {
        self.state.tick
    }

    fn check(&self) -> Check {
        self.state.check
    }

    fn base(&self) -> CellRebuilt {
        self.clone()
    }
}

/// The host's last stepped snapshots of the current epoch, oldest first,
/// shared by every client's frames. A classic session keeps `SERVER_RING`. In
/// a session with several active cells there is a ring of `CELL_RING` views
/// for each stay of a cell with a client. Its epoch does not change.
#[derive(Debug, Clone)]
pub struct ServerRing<S = Stepped> {
    epoch: u16,
    held: VecDeque<S>,
    capacity: usize,
}

/// One client's newest confirmed snapshot (epoch, tick), which is its
/// baseline while the ring holds it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Confirmed(pub Option<(u16, u64)>);

impl<S: Sent> ServerRing<S> {
    pub fn new(epoch: u16) -> Self {
        ServerRing::with_capacity(epoch, SERVER_RING)
    }

    pub fn with_capacity(epoch: u16, capacity: usize) -> Self {
        ServerRing {
            epoch,
            held: VecDeque::with_capacity(capacity),
            capacity,
        }
    }

    pub fn epoch(&self) -> u16 {
        self.epoch
    }

    /// A module install: a new epoch, nothing held from the old one.
    pub fn begin_epoch(&mut self, epoch: u16) {
        self.epoch = epoch;
        self.held.clear();
    }

    /// Keeps a newly stepped snapshot, forgetting the oldest beyond the
    /// ring's capacity (and any not older than it: time went back, as after
    /// a restore). The newest before it goes too if it was never read
    /// (`Sent::was_read`): no frame was made of it, so no client holds it as
    /// a baseline.
    pub fn push(&mut self, stepped: S) {
        while self
            .held
            .back()
            .is_some_and(|last| last.tick() >= stepped.tick() || !last.was_read())
        {
            self.held.pop_back();
        }
        if self.held.len() == self.capacity {
            self.held.pop_front();
        }
        self.held.push_back(stepped);
    }

    pub fn newest(&self) -> Option<&S> {
        self.held.back()
    }

    pub fn oldest(&self) -> Option<&S> {
        self.held.front()
    }

    /// Snapshots held.
    pub fn len(&self) -> usize {
        self.held.len()
    }

    pub fn is_empty(&self) -> bool {
        self.held.is_empty()
    }

    pub fn get(&self, tick: u64) -> Option<&S> {
        let at = self.held.binary_search_by_key(&tick, S::tick).ok()?;
        self.held.get(at)
    }

    /// Drops the snapshots that are older than `tick`. A message of the client
    /// that names one of them is wrong from then on.
    pub fn forget_before(&mut self, tick: u64) {
        while (self.held.front()).is_some_and(|oldest| oldest.tick() < tick) {
            self.held.pop_front();
        }
    }

    /// Takes a client's confirmation of (epoch, tick) if it is of this
    /// epoch, of a snapshot this ring stepped, and newer than the one it
    /// had; whether it did.
    pub fn confirm(&self, confirmed: &mut Confirmed, epoch: u16, tick: u64) -> bool {
        let newer = match confirmed.0 {
            Some((had_epoch, had)) if had_epoch == self.epoch => tick > had,
            _ => true,
        };
        let known = self.newest().is_some_and(|newest| tick <= newest.tick());
        if epoch == self.epoch && known && newer {
            *confirmed = Confirmed(Some((epoch, tick)));
            return true;
        }
        false
    }

    /// The baseline for a client: its confirmed snapshot, if of this epoch
    /// and still held; `None` means a keyframe.
    pub fn baseline(&self, confirmed: &Confirmed) -> Option<&S> {
        match confirmed.0 {
            Some((epoch, tick)) if epoch == self.epoch => self.get(tick),
            _ => None,
        }
    }
}

impl ServerRing {
    /// Appends the frame of the newest snapshot for a client that
    /// confirmed `confirmed`; false if nothing was stepped yet.
    pub fn frame(&self, confirmed: &Confirmed, out: &mut Vec<u8>) -> bool {
        let Some(now) = self.newest() else {
            return false;
        };
        let base = self.baseline(confirmed).filter(|base| base.tick < now.tick);
        encode_frame(self.epoch, now, base, out);
        true
    }
}

/// A client's last `capacity` rebuilt snapshots of the current epoch (a
/// network's `CLIENT_RING`), by tick: the baselines its frames are rebuilt
/// against. In a session with several active cells each cell has a ring of
/// `CellRebuilt`, whose epoch is the one of the cell's stay.
#[derive(Debug, Clone)]
pub struct ClientRing<R = Rebuilt> {
    epoch: u16,
    held: VecDeque<R>,
    capacity: usize,
    /// The newest baseline that a frame named. The host uses it until it hears that the client
    /// has a newer snapshot, so it stays even when newer snapshots fill the ring.
    base: Option<u64>,
}

impl<R: Held> ClientRing<R> {
    pub fn new(epoch: u16, capacity: usize) -> Self {
        ClientRing {
            epoch,
            held: VecDeque::with_capacity(capacity),
            capacity,
            base: None,
        }
    }

    pub fn epoch(&self) -> u16 {
        self.epoch
    }

    pub fn capacity(&self) -> usize {
        self.capacity
    }

    /// A module install: a new epoch, starting from `first` (the install's
    /// result, computed here) when there is one.
    pub fn begin_epoch(&mut self, epoch: u16, first: Option<R>) {
        self.epoch = epoch;
        self.held.clear();
        self.held.extend(first);
        self.base = None;
    }

    /// The newest snapshot held: what the client confirms.
    pub fn newest(&self) -> Option<&R> {
        self.held.back()
    }

    /// Mutable access to the newest snapshot held (for desync attribution tests).
    #[doc(hidden)]
    pub fn newest_mut(&mut self) -> Option<&mut R> {
        self.held.back_mut()
    }

    /// Snapshots held.
    pub fn len(&self) -> usize {
        self.held.len()
    }

    pub fn is_empty(&self) -> bool {
        self.held.is_empty()
    }

    /// The newest snapshot held at or before `tick`, and the oldest after
    /// it: the two a presentation blends between at `tick`.
    pub fn around(&self, tick: u64) -> (Option<&R>, Option<&R>) {
        let after = self.held.partition_point(|held| held.tick() <= tick);
        let before = after.checked_sub(1).and_then(|at| self.held.get(at));
        (before, self.held.get(after))
    }

    /// The snapshots before `tick`, newest first.
    pub fn before(&self, tick: u64) -> impl Iterator<Item = &R> {
        let to = self.held.partition_point(|held| held.tick() < tick);
        self.held.range(..to).rev()
    }

    /// The snapshots after `tick`, oldest first.
    pub fn after(&self, tick: u64) -> impl Iterator<Item = &R> {
        let from = self.held.partition_point(|held| held.tick() <= tick);
        self.held.range(from..)
    }

    pub fn get(&self, tick: u64) -> Option<&R> {
        let at = self.held.binary_search_by_key(&tick, R::tick).ok()?;
        self.held.get(at)
    }

    /// Whether the frame `header` heads is held already: its tick is, and
    /// it is no keyframe of another state than the one held there. A
    /// client keeps the install it computed itself as its epoch's first
    /// snapshot. When the host's world at that tick is not the same, the
    /// host sends that tick's keyframe, and the keyframe takes the
    /// computed snapshot's place.
    pub fn holds(&self, header: &FrameHeader) -> bool {
        self.held
            .binary_search_by_key(&header.tick, R::tick)
            .is_ok_and(|at| header.baseline.is_some() || self.held[at].check() == header.check)
    }

    /// Takes a frame that `rebuild` rebuilds against the baseline it names,
    /// and keeps it. A tick already held is returned as it is (a duplicate
    /// datagram), unless the frame is a keyframe of another state (`holds`).
    fn take(
        &mut self,
        header: FrameHeader,
        delta: &[u8],
        rebuild: impl FnOnce(&FrameHeader, &[u8], Option<R::Base>) -> Result<R, CodecError>,
    ) -> Result<&R, CodecError> {
        match self.begin(header, delta)? {
            Begun::Held(at) => Ok(&self.held[at]),
            Begun::New {
                header,
                delta,
                base,
            } => {
                let rebuilt = rebuild(&header, delta, base)?;
                self.keep(rebuilt)
            }
        }
    }

    /// The place of the snapshot that goes when a full ring takes another. It is the oldest one,
    /// or the one after it while the oldest one is the baseline of the frames that come.
    fn first_to_go(&self) -> usize {
        let is_base = (self.held.front()).is_some_and(|oldest| self.base == Some(oldest.tick()));
        usize::from(is_base && self.capacity > 1)
    }

    /// Whether a snapshot that would come to the place `at` is too old for the full ring.
    fn is_stale(&self, at: usize) -> bool {
        self.held.len() == self.capacity && at <= self.first_to_go()
    }

    /// What `receive` does before the rebuild. The caller then rebuilds
    /// the frame, on a thread of its own if it wants, and hands the result
    /// to `keep`. Nothing may be kept in between.
    pub fn begin<'f>(
        &mut self,
        header: FrameHeader,
        delta: &'f [u8],
    ) -> Result<Begun<'f, R::Base>, CodecError> {
        if header.epoch != self.epoch {
            return Err(CodecError::Epoch {
                frame: header.epoch,
                here: self.epoch,
            });
        }
        match self.held.binary_search_by_key(&header.tick, R::tick) {
            Ok(held) if self.holds(&header) => return Ok(Begun::Held(held)),
            Ok(_) => {}
            Err(at) if self.is_stale(at) => {
                return Err(CodecError::Stale { tick: header.tick });
            }
            Err(_) => {}
        }
        let base = match header.baseline {
            None => None,
            Some(tick) => {
                let held = self.get(tick).ok_or(CodecError::NoBaseline { tick })?;
                let base = held.base();
                self.base = self.base.max(Some(tick));
                Some(base)
            }
        };
        Ok(Begun::New {
            header,
            delta,
            base,
        })
    }

    /// Keeps a snapshot rebuilt from a frame `begin` took.
    pub fn keep(&mut self, rebuilt: R) -> Result<&R, CodecError> {
        let at = match self.held.binary_search_by_key(&rebuilt.tick(), R::tick) {
            // A keyframe of another state than the one held at its tick
            // (`holds`) takes its place. What was kept after it was
            // rebuilt from the state it replaces, so it goes too.
            Ok(held) if self.held[held].check() != rebuilt.check() => {
                self.held.truncate(held);
                self.held.push_back(rebuilt);
                return Ok(&self.held[held]);
            }
            Ok(held) => return Ok(&self.held[held]),
            Err(at) if self.is_stale(at) => {
                return Err(CodecError::Stale {
                    tick: rebuilt.tick(),
                });
            }
            Err(at) => at,
        };
        let is_full = self.held.len() == self.capacity;
        let gone = self.first_to_go();
        self.held.insert(at, rebuilt);
        // In a full ring `at` is past the one that goes.
        let at = if is_full {
            self.held.remove(gone);
            at - 1
        } else {
            at
        };
        Ok(&self.held[at])
    }
}

impl ClientRing {
    /// Rebuilds a received frame and keeps it (`take`).
    pub fn receive(&mut self, frame: &[u8]) -> Result<&Rebuilt, CodecError> {
        let (header, delta) = FrameHeader::read(frame)?;
        self.receive_read(header, Form::Classic, delta)
    }

    /// `receive` for a snapshot whose header was read already.
    pub fn receive_read(
        &mut self,
        header: FrameHeader,
        form: Form,
        delta: &[u8],
    ) -> Result<&Rebuilt, CodecError> {
        self.take(header, delta, |header, delta, base| {
            form.rebuild(header, delta, base.as_deref())
        })
    }
}

impl ClientRing<CellRebuilt> {
    /// Rebuilds a received snapshot of `cell` and keeps it (`take`).
    /// `waiting` are the places of the rows that wait in it. For each of them
    /// this and the later snapshots learn the newest state that the client has
    /// seen (`CellRebuilt::newest`).
    pub fn receive_cell(
        &mut self,
        cell: u32,
        header: FrameHeader,
        delta: &[u8],
        waiting: &[u32],
    ) -> Result<&CellRebuilt, CodecError> {
        match self.begin(header, delta)? {
            Begun::Held(at) => Ok(&self.held[at]),
            Begun::New {
                header,
                delta,
                base,
            } => {
                let rebuilt = rebuild_state(cell, &header, delta, base.as_ref(), waiting)?;
                self.keep_cell(rebuilt)
            }
        }
    }

    /// Keeps a snapshot of a cell that the caller rebuilt from a frame `begin`
    /// took (`keep`), and tells it and the later ones the newest states of the
    /// rows that wait in them.
    pub fn keep_cell(&mut self, rebuilt: CellRebuilt) -> Result<&CellRebuilt, CodecError> {
        let (tick, check) = (rebuilt.tick(), rebuilt.check());
        let known = self.get(tick).is_some_and(|held| held.check() == check);
        self.keep(rebuilt)?;
        let at = (self.held)
            .binary_search_by_key(&tick, CellRebuilt::tick)
            .map_err(|_| CodecError::Stale { tick })?;
        if !known {
            remember(&mut self.held, at);
        }
        Ok(&self.held[at])
    }
}

/// A received frame before its rebuild (`ClientRing::begin`).
pub enum Begun<'f, B = Arc<Parts>> {
    /// Its tick is held already, here.
    Held(usize),
    /// Its header, its packed delta and its baseline (`Held::base`), which
    /// are what a rebuild takes. A keyframe has no baseline.
    New {
        header: FrameHeader,
        delta: &'f [u8],
        base: Option<B>,
    },
}
