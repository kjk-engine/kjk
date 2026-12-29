//! What the program of a project does with the universe that it runs (docs/SERVER.md, "What your
//! program can read and change").

use net::NetTime;
use net::session::server::Server;
use sim::action::HostOrder;
use sim::interest::AddedInterest;
use sim::{CellId, Universe};
use universe_host::{Landed, UniverseHost};

/// A part of the program of a project that looks at its universe after each tick, for example to
/// write into a database. `World::program` makes it. It runs on the thread that talks to the
/// players, so it must not wait for a disk or a network.
pub trait Program {
    /// `landed` are the ticks that ended since the last call, in their order. There is at least
    /// one, and no tick is left out. After a crash the universe goes on from its last save, so the
    /// ticks since then come again.
    fn after(&mut self, landed: &[Landed], run: &mut Running<'_>);

    /// The universe stops, and nothing can change any more. `landed` are the ticks that ended
    /// since the last call of `after`. There can be none.
    fn end(&mut self, _landed: &[Landed]) {}
}

/// The universe between two ticks.
pub struct Running<'a> {
    pub(crate) host: &'a mut UniverseHost,
    pub(crate) server: &'a mut Server,
    pub(crate) now: NetTime,
    /// The setting `hide_unknown_ships`.
    pub(crate) by_sensors: bool,
    /// The ticks that ended while the program read the universe.
    pub(crate) landed: Vec<Landed>,
    pub(crate) has_read: bool,
}

impl Running<'_> {
    /// The last tick that has begun. An order counts from a later one.
    pub fn tick(&self) -> u64 {
        self.host.tick()
    }

    /// Changes something in the world with the next tick ([`UniverseHost::order`]). `cell` is for
    /// a new ship. The orders wait while a player holds the game.
    pub fn order(&mut self, cell: Option<CellId>, order: HostOrder) {
        self.host.order(cell, order);
    }

    /// Changes what the players are sent, for example whom they may not know of. It counts until
    /// the next call. The setting `hide_unknown_ships` counts in any case.
    pub fn set_interest(&mut self, added: AddedInterest) {
        let added = AddedInterest {
            by_sensors: added.by_sensors || self.by_sensors,
            ..added
        };
        self.host.add_interest(self.server, added);
    }

    /// Reads the whole universe. The game waits for it, and the next recording begins
    /// afterwards, so this is for rare questions. The snapshots of the finished ticks have
    /// the cells that run ([`Landed::stepped`]), and they take no time. The answer is None when
    /// the universe is broken.
    pub fn read<R>(&mut self, look: impl FnOnce(&Universe) -> R) -> Option<R> {
        let look = |universe: &mut Universe| look(universe);
        let (done, landed) = self.host.with_universe(self.now, self.server, look);
        self.landed.extend(landed);
        self.has_read = true;
        done
    }
}
