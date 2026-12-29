//! Portals that wait for the players' clients.
//!
//! In co-op a character can reach a portal before its player's client has the
//! cell behind it. The character then stays on its side, as if the portal was
//! closed for it. It can still be seen, hurt, moved and grabbed. The host says
//! with [`Action::CellReady`](crate::action::Action::CellReady) when a client
//! has a cell, so a recording has the tick in which a portal opened for a
//! player, and a replay needs no client.
//!
//! A player in an area can also want to sit down in a craft at a port that leads into this area
//! (`crate::universe_ports`). The client of a player on foot does not have the cell of the craft,
//! because the player sees nothing of it. The universe then remembers the wish and says that the
//! player comes into that cell ([`Universe::coming_cells`]). The player sits down as soon as the
//! client has it.

use std::collections::{BTreeMap, BTreeSet};

use bevy_ecs::query::Allow;
use sim_core::{CellId, SimId};
use sim_world::{Avatar, Away, Fighter, Id};

use crate::cell_world::CellWorld;
use crate::input::Seat;
use crate::notice::Notice;
use crate::universe::Universe;
use crate::universe_aboard::WayToSeat;
use crate::wire::{DecodeError, Reader, Writer};

/// Whether portals wait, and which cells each player's client has.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PortalWaits {
    /// Off in every game that no host turned it on for. A save has it, and a
    /// game that is loaded does not take it from there.
    pub on: bool,
    /// Only active cells are in it.
    pub ready: BTreeSet<(Seat, CellId)>,
    /// The players whose ship went into a cell of open space although their clients do not have
    /// it yet, because it had waited long enough. Until then the ship does what it does for a
    /// player who lost the connection.
    pub late: BTreeSet<(Seat, CellId)>,
    /// The players who want to sit down in a craft at a port, and whose clients do not have the
    /// cell of the craft yet.
    pub sitting: BTreeMap<Seat, SeatWish>,
}

/// A seat that a player waits for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SeatWish {
    pub craft: SimId,
    /// The number of the seat in the craft.
    pub nth: u8,
    /// Since when the player waits, in milliseconds of the universe's clock.
    pub since_ms: u64,
}

impl PortalWaits {
    pub(crate) fn encode(&self, out: &mut Writer) {
        out.u8(u8::from(self.on));
        for list in [&self.ready, &self.late] {
            out.u32(list.len() as u32);
            for (seat, cell) in list {
                out.u8(seat.0);
                out.u32(cell.0);
            }
        }
        out.u32(self.sitting.len() as u32);
        for (seat, wish) in &self.sitting {
            out.u8(seat.0);
            out.u32(wish.craft.0);
            out.u8(wish.nth);
            out.u64(wish.since_ms);
        }
    }

    /// Reads what [`Self::encode`] wrote. A universe from before players could wait for a seat
    /// has nothing about it, and then `has_wishes` is false.
    pub(crate) fn decode(input: &mut Reader<'_>, has_wishes: bool) -> Result<Self, DecodeError> {
        let mut waits = Self {
            on: input.u8()? != 0,
            ..Self::default()
        };
        for list in [&mut waits.ready, &mut waits.late] {
            for _ in 0..input.u32()? {
                list.insert((Seat(input.u8()?), CellId(input.u32()?)));
            }
        }
        let wishes = if has_wishes { input.u32()? } else { 0 };
        for _ in 0..wishes {
            let seat = Seat(input.u8()?);
            let wish = SeatWish {
                craft: SimId(input.u32()?),
                nth: input.u8()?,
                since_ms: input.u64()?,
            };
            waits.sitting.insert(seat, wish);
        }
        Ok(waits)
    }
}

/// Who waits at portals in one tick.
pub(crate) struct Waiting<'a> {
    ready: &'a BTreeSet<(Seat, CellId)>,
    /// Whose body a character is.
    seats: BTreeMap<SimId, Seat>,
    /// The cell of each player's body.
    homes: BTreeMap<Seat, CellId>,
}

impl<'a> Waiting<'a> {
    /// There is no answer when portals do not wait.
    pub fn of(waits: &'a PortalWaits, cells: &mut BTreeMap<CellId, CellWorld>) -> Option<Self> {
        waits.on.then_some(())?;
        let (mut seats, mut homes) = (BTreeMap::new(), BTreeMap::new());
        for (cell, world) in cells.iter_mut().map(|(id, cell)| (*id, cell.peek())) {
            let mut all = world.query_filtered::<(&Id, &Avatar), Allow<Away>>();
            for (id, avatar) in all.iter(world) {
                seats.insert(id.0, avatar.0);
                homes.insert(avatar.0, cell);
            }
        }
        Some(Self {
            ready: &waits.ready,
            seats,
            homes,
        })
    }

    /// Whether the character `id` has to stay in `from` instead of going to
    /// `to`. A companion waits with the character of `leader`, whom it follows.
    /// A creature without a player never waits.
    pub fn stays(&self, id: SimId, leader: Option<Seat>, from: CellId, to: CellId) -> bool {
        let leader = leader.filter(|seat| self.homes.get(seat) == Some(&from));
        (self.seats.get(&id).copied().or(leader))
            .is_some_and(|seat| !self.ready.contains(&(seat, to)))
    }
}

/// With whom `fighter` is locked together, so that both stay in one cell.
pub(crate) fn locked_with(fighter: &Fighter) -> impl Iterator<Item = SimId> {
    let lock = fighter.saber.lock.as_ref().map(|lock| lock.enemy);
    let grapple = fighter.grapple.as_ref().map(|grapple| grapple.partner);
    lock.into_iter().chain(grapple)
}

/// `id` and everybody who is locked together with it. `fighter` is how it fights.
pub(crate) fn with_locked(
    id: SimId,
    fighter: Option<&Fighter>,
) -> impl Iterator<Item = SimId> + use<'_> {
    std::iter::once(id).chain(fighter.into_iter().flat_map(locked_with))
}

/// Adds to `staying` everybody who is locked together with one of them.
pub(crate) fn with_partners(staying: &mut BTreeSet<SimId>, pairs: &[(SimId, SimId)]) {
    let mut found = true;
    while found {
        found = false;
        for (one, other) in pairs {
            if staying.contains(one) != staying.contains(other) {
                staying.extend([*one, *other]);
                found = true;
            }
        }
    }
}

impl Universe {
    /// Whether a portal waits until a player's client has the cell behind it.
    pub fn portals_wait(&self) -> bool {
        self.waits.on
    }

    /// The host sets this before the first tick, when its players' clients load
    /// the cells one by one. It is off in every other game, and in every game
    /// that was just loaded. A recording begins with it as it was, so a replay
    /// needs no host.
    pub fn set_portals_wait(&mut self, on: bool) {
        self.waits.on = on;
    }

    /// The cells that the clients have, with the seat of each client.
    pub fn ready_cells(&self) -> &BTreeSet<(Seat, CellId)> {
        &self.waits.ready
    }

    /// Notes what `Action::CellReady` says.
    pub(crate) fn note_ready(&mut self, seat: Seat, cell: CellId, ready: bool) {
        if !ready {
            self.waits.ready.remove(&(seat, cell));
        } else if self.cell(cell).is_some() {
            self.waits.ready.insert((seat, cell));
            self.waits.late.remove(&(seat, cell));
        }
    }

    /// Whether the player `seat` has to wait before going `way` to the seat `nth` of `craft`,
    /// because the client does not have the cell of the craft. The universe then remembers what
    /// the player wants.
    pub(crate) fn waits_for_seat(
        &mut self,
        seat: Seat,
        way: &WayToSeat,
        (craft, nth): (SimId, u8),
    ) -> bool {
        if !self.is_held_back(Some(seat), way.cells.1) {
            return false;
        }
        let since_ms = self.campaign().clock.time_ms;
        let wish = SeatWish {
            craft,
            nth,
            since_ms,
        };
        self.waits.sitting.insert(seat, wish);
        true
    }

    /// The players whose wait for a seat is over because their clients have the cell of the craft
    /// now, each with the craft and the seat. The players in `asked` want something else now, so
    /// their old wishes are dropped. So is the wish of a player who went away from the port or
    /// waited too long. These two hear that it does not work.
    pub(crate) fn seats_waited_for(&mut self, asked: &[Seat]) -> Vec<(Seat, SimId, u8)> {
        let mut over = Vec::new();
        if self.waits.sitting.is_empty() {
            return over;
        }
        let now_ms = self.campaign().clock.time_ms;
        let most_ms = self.rules().space.cells.area_wait_ms;
        for (seat, wish) in std::mem::take(&mut self.waits.sitting) {
            if asked.contains(&seat) {
                continue;
            }
            // Somebody who left the area by another way has forgotten the craft.
            let Some(way) = self.way_through_port(seat, (wish.craft, wish.nth)) else {
                continue;
            };
            let waits = |way: &WayToSeat| self.is_held_back(Some(seat), way.cells.1);
            let is_late = now_ms.saturating_sub(wish.since_ms) >= most_ms;
            let why = match way {
                Ok(way) if !waits(&way) => {
                    over.push((seat, wish.craft, wish.nth));
                    continue;
                }
                Ok(_) if !is_late => {
                    self.waits.sitting.insert(seat, wish);
                    continue;
                }
                Ok(_) => Notice::CannotUse,
                Err(why) => why,
            };
            if let Some(here) = self.seat_cell(seat) {
                self.tell(here, seat, why);
            }
        }
        over
    }

    /// The cell of the craft in which the player `seat` waits to sit down.
    pub(crate) fn cell_of_wish(&self, seat: Seat) -> Option<CellId> {
        self.entity_cell(self.waits.sitting.get(&seat)?.craft)
    }

    /// The players whose ship is in `cell` while their clients do not have it, because it did
    /// not wait any longer.
    pub(crate) fn late_in(&self, cell: CellId) -> BTreeSet<Seat> {
        let late = self.waits.late.iter().filter(|(_, own)| *own == cell);
        late.map(|(seat, _)| *seat).collect()
    }

    /// Whether an open portal lets the character of `seat` into `cell`.
    pub fn lets_through(&self, seat: Seat, cell: CellId) -> bool {
        self.cell(cell).is_some() && (!self.waits.on || self.waits.ready.contains(&(seat, cell)))
    }
}
