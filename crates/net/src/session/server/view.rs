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
use sim::{EntityPart, Parts, Seat, SimId, Snapshot, Unknown};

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
    /// The player is sent only what the sensors know (`sim::Unknown::by_sensors`).
    pub by_sensors: bool,
}

impl SeatView {
    /// Whether there is something that the player may not know of.
    pub fn hides(&self) -> bool {
        !self.unknown().is_nothing()
    }

    fn unknown(&self) -> Unknown<'_> {
        Unknown {
            hidden: &self.hidden,
            sealed: &self.sealed,
            by_sensors: self.by_sensors,
        }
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
            Some(snapshot) => snapshot.without(self.unknown(), Some(parts)),
            None => Snapshot::join(newest.parts())
                .expect("the parts of a snapshot join")
                .without(self.unknown(), Some(parts)),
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
        let by_sensors = self.by_sensors;
        for (slot, first) in self.connections.iter_mut().flatten().zip(first) {
            let added = self.hidden.get(&slot.conn.seat);
            match &mut slot.conn.view {
                // What the sensors have not found stays hidden until the next reading.
                Some(view) if view.by_sensors && by_sensors => {
                    let view = Arc::make_mut(view);
                    let added = added.into_iter().flat_map(|added| added.iter().copied());
                    let added = added.filter(|id| !view.always.contains(id));
                    Arc::make_mut(&mut view.hidden).extend(added);
                }
                Some(view) => {
                    let (hidden, by_sensors) = first.map_or_else(
                        || (Arc::default(), false),
                        |first| (first.hidden, first.by_sensors),
                    );
                    let view = Arc::make_mut(view);
                    (view.hidden, view.by_sensors) = (hidden, by_sensors);
                }
                view => *view = first.map(Arc::new),
            }
        }
    }

    /// Says whether players are sent only what their sensors know
    /// (`sim::interest::AddedInterest::by_sensors`). The host calls this before
    /// `Server::set_hidden`. Until the host has read what the sensors of a player know, the
    /// player is sent no craft but the own one.
    pub fn set_by_sensors(&mut self, by_sensors: bool) {
        self.by_sensors = by_sensors;
    }

    /// What the player in `seat` begins with when something is hidden from it.
    /// The own character never is.
    pub(super) fn first_view(&self, seat: Seat) -> Option<SeatView> {
        let added = self.hidden.get(&seat);
        if added.is_none() && !self.by_sensors {
            return None;
        }
        let mut hidden = added.map_or_else(Arc::default, Arc::clone);
        let newest = self.ring.newest();
        let newest = newest.map(|newest| Snapshot::join(newest.parts()).expect("the parts join"));
        let own = newest.as_ref().and_then(|newest| newest.body(seat));
        let crafts = newest.as_ref().map_or(&[][..], |newest| &newest.crafts);
        let by_sensors = self.by_sensors && !crafts.is_empty();
        if by_sensors {
            let on = |id: SimId| {
                let at = crafts.binary_search_by_key(&id, |(id, _)| *id).ok()?;
                Some(crafts[at].1.attached?.parent)
            };
            let carrier = own.and_then(|own| on(own.id));
            let is_own =
                |id: SimId| carrier.is_some() && (Some(id) == carrier || on(id) == carrier);
            let others = crafts.iter().map(|(id, _)| *id).filter(|id| !is_own(*id));
            Arc::make_mut(&mut hidden).extend(others);
        } else if added.is_none() {
            return None;
        }
        if let Some(own) = own.filter(|own| hidden.contains(&own.id)) {
            Arc::make_mut(&mut hidden).remove(&own.id);
        }
        Some(SeatView {
            eye: own.map_or([0.0; 3], |own| own.position),
            always: own.map(|own| own.id).into_iter().collect(),
            hidden,
            sealed: Hidden::default(),
            by_sensors,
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
        let hides = cell.by_sensors || !wanted.hidden.is_empty() || !wanted.sealed.is_empty();
        if self.view.is_none() && !hides && !more {
            return;
        }
        self.view = Some(Arc::new(SeatView {
            eye: cell.eye.at,
            always: cell.always.clone(),
            hidden: wanted.hidden.clone(),
            sealed: wanted.sealed.clone(),
            by_sensors: cell.by_sensors,
        }));
    }
}
