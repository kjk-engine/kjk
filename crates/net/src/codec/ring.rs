//! Baselines: which snapshots each side keeps, so a frame's delta has a
//! baseline both ends hold. The host keeps one ring for every client and a
//! confirmation per client; a client keeps the snapshots it rebuilt.

use std::collections::VecDeque;
use std::sync::Arc;

use sim::Parts;

use super::{Check, CodecError, Form, FrameHeader, Rebuilt, SERVER_RING, Stepped, encode_frame};

/// The host's last `SERVER_RING` stepped snapshots of the current epoch,
/// oldest first, shared by every client's frames.
#[derive(Debug, Clone)]
pub struct ServerRing {
    epoch: u16,
    held: VecDeque<Stepped>,
}

/// One client's newest confirmed snapshot (epoch, tick), which is its
/// baseline while the ring holds it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Confirmed(pub Option<(u16, u64)>);

impl ServerRing {
    pub fn new(epoch: u16) -> ServerRing {
        ServerRing {
            epoch,
            held: VecDeque::with_capacity(SERVER_RING),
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

    /// Keeps a newly stepped snapshot, forgetting the oldest beyond
    /// `SERVER_RING` (and any not older than it: time went back, as after
    /// a restore). The newest before it goes too if it was never read
    /// (`Stepped::is_split`): no frame was made of it, so no client holds
    /// it as a baseline.
    pub fn push(&mut self, stepped: Stepped) {
        while self
            .held
            .back()
            .is_some_and(|last| last.tick >= stepped.tick || !last.is_split())
        {
            self.held.pop_back();
        }
        if self.held.len() == SERVER_RING {
            self.held.pop_front();
        }
        self.held.push_back(stepped);
    }

    pub fn newest(&self) -> Option<&Stepped> {
        self.held.back()
    }

    pub fn oldest(&self) -> Option<&Stepped> {
        self.held.front()
    }

    /// Snapshots held.
    pub fn len(&self) -> usize {
        self.held.len()
    }

    pub fn is_empty(&self) -> bool {
        self.held.is_empty()
    }

    pub fn get(&self, tick: u64) -> Option<&Stepped> {
        let at = self
            .held
            .binary_search_by_key(&tick, |held| held.tick)
            .ok()?;
        self.held.get(at)
    }

    /// Takes a client's confirmation of (epoch, tick) if it is of this
    /// epoch, of a snapshot this ring stepped, and newer than the one it
    /// had; whether it did.
    pub fn confirm(&self, confirmed: &mut Confirmed, epoch: u16, tick: u64) -> bool {
        let newer = match confirmed.0 {
            Some((had_epoch, had)) if had_epoch == self.epoch => tick > had,
            _ => true,
        };
        let known = self.newest().is_some_and(|newest| tick <= newest.tick);
        if epoch == self.epoch && known && newer {
            *confirmed = Confirmed(Some((epoch, tick)));
            return true;
        }
        false
    }

    /// The baseline for a client: its confirmed snapshot, if of this epoch
    /// and still held; `None` means a keyframe.
    pub fn baseline(&self, confirmed: &Confirmed) -> Option<&Stepped> {
        match confirmed.0 {
            Some((epoch, tick)) if epoch == self.epoch => self.get(tick),
            _ => None,
        }
    }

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
/// against.
#[derive(Debug, Clone)]
pub struct ClientRing {
    epoch: u16,
    held: VecDeque<Rebuilt>,
    capacity: usize,
}

impl ClientRing {
    pub fn new(epoch: u16, capacity: usize) -> ClientRing {
        ClientRing {
            epoch,
            held: VecDeque::with_capacity(capacity),
            capacity,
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
    pub fn begin_epoch(&mut self, epoch: u16, first: Option<Rebuilt>) {
        self.epoch = epoch;
        self.held.clear();
        self.held.extend(first);
    }

    /// The newest snapshot held: what the client confirms.
    pub fn newest(&self) -> Option<&Rebuilt> {
        self.held.back()
    }

    /// Mutable access to the newest snapshot held (for desync attribution tests).
    #[doc(hidden)]
    pub fn newest_mut(&mut self) -> Option<&mut Rebuilt> {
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
    pub fn around(&self, tick: u64) -> (Option<&Rebuilt>, Option<&Rebuilt>) {
        let after = self.held.partition_point(|held| held.tick <= tick);
        let before = after.checked_sub(1).and_then(|at| self.held.get(at));
        (before, self.held.get(after))
    }

    pub fn get(&self, tick: u64) -> Option<&Rebuilt> {
        let at = self
            .held
            .binary_search_by_key(&tick, |held| held.tick)
            .ok()?;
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
            .binary_search_by_key(&header.tick, |held| held.tick)
            .is_ok_and(|at| header.baseline.is_some() || same(&self.held[at], header.check))
    }

    /// Rebuilds a received frame against the baseline it names and keeps
    /// it. A tick already held is returned as it is (a duplicate datagram),
    /// unless the frame is a keyframe of another state (`holds`).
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
        match self.begin(header, delta)? {
            Begun::Held(at) => Ok(&self.held[at]),
            Begun::New {
                header,
                delta,
                base,
            } => {
                let rebuilt = form.rebuild(&header, delta, base.as_deref())?;
                self.keep(rebuilt)
            }
        }
    }

    /// What `receive` does before the rebuild. The caller then rebuilds
    /// the frame, on a thread of its own if it wants, and hands the result
    /// to `keep`. Nothing may be kept in between.
    pub fn begin<'f>(&self, header: FrameHeader, delta: &'f [u8]) -> Result<Begun<'f>, CodecError> {
        if header.epoch != self.epoch {
            return Err(CodecError::Epoch {
                frame: header.epoch,
                here: self.epoch,
            });
        }
        match self
            .held
            .binary_search_by_key(&header.tick, |held| held.tick)
        {
            Ok(held) if self.holds(&header) => return Ok(Begun::Held(held)),
            Ok(_) => {}
            Err(0) if self.held.len() == self.capacity => {
                return Err(CodecError::Stale { tick: header.tick });
            }
            Err(_) => {}
        }
        let base = match header.baseline {
            None => None,
            Some(tick) => {
                Some((self.get(tick).ok_or(CodecError::NoBaseline { tick })?.parts).clone())
            }
        };
        Ok(Begun::New {
            header,
            delta,
            base,
        })
    }

    /// Keeps a snapshot rebuilt from a frame `begin` took.
    pub fn keep(&mut self, rebuilt: Rebuilt) -> Result<&Rebuilt, CodecError> {
        let at = match self
            .held
            .binary_search_by_key(&rebuilt.tick, |held| held.tick)
        {
            // A keyframe of another state than the one held at its tick
            // (`holds`) takes its place. What was kept after it was
            // rebuilt from the state it replaces, so it goes too.
            Ok(held) if !same(&self.held[held], Check::of(&rebuilt.snapshot.hash())) => {
                self.held.truncate(held);
                self.held.push_back(rebuilt);
                return Ok(&self.held[held]);
            }
            Ok(held) => return Ok(&self.held[held]),
            Err(0) if self.held.len() == self.capacity => {
                return Err(CodecError::Stale { tick: rebuilt.tick });
            }
            Err(at) => at,
        };
        self.held.insert(at, rebuilt);
        // Over-full only if it was full, when `at` is past the oldest.
        let at = if self.held.len() > self.capacity {
            self.held.pop_front();
            at - 1
        } else {
            at
        };
        Ok(&self.held[at])
    }
}

/// Whether `held` is the state `check` names.
fn same(held: &Rebuilt, check: Check) -> bool {
    Check::of(&held.snapshot.hash()) == check
}

/// A received frame before its rebuild (`ClientRing::begin`).
pub enum Begun<'f> {
    /// Its tick is held already, here.
    Held(usize),
    /// Its header, its packed delta and its baseline's parts, which are
    /// what `rebuild` takes. A keyframe has no baseline.
    New {
        header: FrameHeader,
        delta: &'f [u8],
        base: Option<Arc<Parts>>,
    },
}
