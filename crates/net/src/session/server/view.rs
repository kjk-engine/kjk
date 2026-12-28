//! What the host added for one player in the classic form: a point of view,
//! entities that are always sent, and entities that the player may not know of
//! (`Server::set_interest`).
//!
//! A game that adds nothing has no `SeatView`, and its players are sent the same
//! bytes as without this file. A player who had one keeps it until the
//! connection ends, because the host then remembers what that player was sent
//! instead of what the world was.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use sim::interest::SeatInterest;
use sim::{EntityPart, Parts, Seat, SimId, Snapshot};

use super::{Connection, Server};
use crate::codec::{Stepped, parts_with};
use crate::session::msg::Message;

/// The entities that a player may not know of.
pub(super) type Hidden = Arc<BTreeSet<SimId>>;

#[derive(Debug, Clone)]
pub(super) struct SeatView {
    /// The place from which the player sees the cell. What is nearer to it is
    /// sent first.
    pub eye: [f32; 3],
    /// The entities whose changes are always sent.
    pub always: Vec<SimId>,
    pub hidden: Hidden,
    /// The crafts of whose goods the player may not know.
    pub sealed: Hidden,
}

impl SeatView {
    /// Whether there is something that the player may not know of.
    pub fn hides(&self) -> bool {
        !self.hidden.is_empty() || !self.sealed.is_empty()
    }

    /// `parts`, which are of the snapshot `newest`, without what the player may
    /// not know of. None when nothing is hidden. `snapshot` is `newest` before
    /// it was split, if the host still has it.
    pub fn told(
        &self,
        newest: &Stepped,
        snapshot: Option<&Snapshot>,
        parts: &Parts,
    ) -> Option<Parts> {
        if !self.hides() {
            return None;
        }
        let snapshot = snapshot.filter(|snapshot| snapshot.tick == newest.tick);
        let redacted = match snapshot {
            Some(snapshot) => snapshot.redacted(&self.hidden, &self.sealed),
            None => Snapshot::join(newest.parts())
                .expect("the parts of a snapshot join")
                .redacted(&self.hidden, &self.sealed),
        };
        let known = |row: &&EntityPart| !self.hidden.contains(&row.id);
        let rows = parts.entities.iter().filter(known).cloned().collect();
        Some(parts_with(parts, rows, redacted.as_ref()))
    }
}

impl Server {
    /// Sets what each player may not know of, instead of what was set before.
    /// The host calls this before a player joins and before
    /// `Server::installed`, so already the first snapshot leaves it out. The
    /// host also names it in `set_interest`, with the point of view.
    pub fn set_hidden(&mut self, hidden: BTreeMap<Seat, Arc<BTreeSet<SimId>>>) {
        self.hidden = hidden;
        let seats = self.connections.iter().flatten().map(|slot| slot.conn.seat);
        let first: Vec<_> = seats.map(|seat| self.first_view(seat)).collect();
        for (slot, first) in self.connections.iter_mut().flatten().zip(first) {
            match &mut slot.conn.view {
                Some(view) => {
                    let hidden = first.map_or_else(Arc::default, |first| first.hidden);
                    Arc::make_mut(view).hidden = hidden;
                }
                view => *view = first.map(Arc::new),
            }
        }
    }

    /// What the player in `seat` begins with when something is hidden from it.
    /// The own character never is.
    pub(super) fn first_view(&self, seat: Seat) -> Option<SeatView> {
        let mut hidden = self.hidden.get(&seat)?.clone();
        let newest = self.ring.newest();
        let newest = newest.map(|newest| Snapshot::join(newest.parts()).expect("the parts join"));
        let own = newest.as_ref().and_then(|newest| newest.body(seat));
        if let Some(own) = own.filter(|own| hidden.contains(&own.id)) {
            Arc::make_mut(&mut hidden).remove(&own.id);
        }
        Some(SeatView {
            eye: own.map_or([0.0; 3], |own| own.position),
            always: own.map(|own| own.id).into_iter().collect(),
            hidden,
            sealed: Hidden::default(),
        })
    }
}

impl Connection {
    /// Whether `message` is of an object that the player may not know of. A
    /// screen is not asked about, because a script opened it for this player.
    pub(super) fn hides(&self, message: &Message) -> bool {
        let of = match message {
            Message::Sound(sound) => sound.object,
            Message::Explosion(explosion) => explosion.mine,
            _ => return false,
        };
        let view = self.view.as_ref();
        view.is_some_and(|view| view.hidden.contains(&SimId(of)))
    }

    /// Takes what the host added for the player. The first cell of `wanted` is
    /// the one that the classic form shows.
    pub(super) fn see(&mut self, wanted: &SeatInterest) {
        let Some(cell) = wanted.cells.first() else {
            return;
        };
        let more = cell.always.iter().any(|id| Some(*id) != wanted.body);
        let hides = !wanted.hidden.is_empty() || !wanted.sealed.is_empty();
        if self.view.is_none() && !hides && !more {
            return;
        }
        self.view = Some(Arc::new(SeatView {
            eye: cell.eye.at,
            always: cell.always.clone(),
            hidden: wanted.hidden.clone(),
            sealed: wanted.sealed.clone(),
        }));
    }
}
