//! The host tells each player with the cell form where the own cell is in the galaxy
//! (`session::places`).

use std::collections::BTreeMap;

use sim::{CellId, InGalaxy};

use super::{Server, send_control};
use crate::NetTime;
use crate::session::msg::Message;
use crate::session::places::{EVERY, is_news};

impl Server {
    /// Tells every player whose cell is in `places` where that cell is, when it changed. The
    /// host's own player is told too, because no snapshot says it.
    pub(super) fn tell_places(
        &mut self,
        now: NetTime,
        tick: u64,
        places: &BTreeMap<CellId, InGalaxy>,
    ) {
        let Some(host) = self.cells.as_deref().filter(|_| tick.is_multiple_of(EVERY)) else {
            return;
        };
        for slot in self.connections.iter_mut().flatten() {
            let conn = &mut slot.conn;
            let home = conn
                .switched_cells()
                .and_then(|cells| Some((cells.home()?, host.home_of(cells)?.0)));
            let Some((cell, epoch)) = home else {
                continue;
            };
            let Some(place) = places.get(&cell) else {
                continue;
            };
            let knows = |(old, stay, told): &(CellId, u16, InGalaxy)| {
                (*old, *stay) == (cell, epoch) && !is_news(told, place)
            };
            if conn.place.as_ref().is_some_and(knows) {
                continue;
            }
            if let Some(message) = conn.bytes_of(&Message::SeatPlace(*place)) {
                send_control(conn, Some(now), message);
                conn.place = Some((cell, epoch, *place));
            }
        }
    }
}
