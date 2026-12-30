//! The host tells the players in an area which crafts are at its ports (`session::ports`).

use std::collections::BTreeMap;

use sim::{CellId, CraftAtPort};

use super::{Server, send_control};
use crate::NetTime;
use crate::session::msg::Message;
use crate::session::ports::EVERY;

impl Server {
    /// Tells every player the crafts at the ports of the own cell, when they changed. `ports` has
    /// the lists of the cells that have any. The host's own player is told too, because no
    /// snapshot says it.
    pub(super) fn tell_ports(
        &mut self,
        now: NetTime,
        tick: u64,
        ports: &BTreeMap<CellId, Vec<CraftAtPort>>,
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
            let crafts = ports.get(&cell).map_or(&[][..], Vec::as_slice);
            // The client keeps only the last list, and only for the cell that it came for.
            let knows = match &conn.ports {
                Some((old, stay, told)) if (*old, *stay) == (cell, epoch) => &told[..],
                _ => &[],
            };
            if knows == crafts {
                continue;
            }
            if let Some(message) = conn.bytes_of(&Message::SeatPorts(crafts.to_vec())) {
                send_control(conn, Some(now), message);
                conn.ports = Some((cell, epoch, crafts.to_vec()));
            }
        }
    }
}
