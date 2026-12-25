//! The host tells each player what the sensors of that player's craft have found
//! (`session::contacts`).

use sim::Snapshot;

use super::{Connection, Server, send_control};
use crate::NetTime;
use crate::session::contacts::{EVERY, SeatContacts};
use crate::session::msg::Message;

impl Connection {
    /// Whether the player knows something else than `now`. A client that has begun with an epoch
    /// knows no contacts and no craft.
    fn has_other_contacts(&self, now: &SeatContacts) -> bool {
        match &self.contacts {
            Some(told) if told.epoch == now.epoch => told != now,
            _ => now.craft.is_some(),
        }
    }
}

impl Server {
    /// Tells every player who joined from elsewhere, and who has the classic form, the contacts of
    /// the own craft in `snapshot` when they changed. A host that gives the server its snapshots in
    /// parts (`stepped_split`) calls this after each step. `stepped_shared` and `stepped_universe`
    /// do it by themselves.
    pub fn tell_contacts(&mut self, now: NetTime, snapshot: &Snapshot) {
        if !snapshot.tick.is_multiple_of(EVERY) {
            return;
        }
        let epoch = self.epoch;
        for slot in self.connections.iter_mut().flatten() {
            let conn = &mut slot.conn;
            if conn.joined && !conn.is_switched() && !self.in_process.contains(&slot.peer) {
                let contacts = SeatContacts::of(snapshot, conn.seat, epoch);
                tell(conn, now, contacts);
            }
        }
    }

    /// The same for the players who have the cell form. The own craft is in the cell of the own
    /// character.
    pub(super) fn tell_contacts_of_cells(&mut self, now: NetTime, tick: u64) {
        let Some(host) = self.cells.as_deref().filter(|_| tick.is_multiple_of(EVERY)) else {
            return;
        };
        for slot in self.connections.iter_mut().flatten() {
            let conn = &mut slot.conn;
            if self.in_process.contains(&slot.peer) {
                continue;
            }
            let seat = conn.seat;
            let home = conn.switched_cells().and_then(|cells| host.home_of(cells));
            if let Some((epoch, snapshot)) = home {
                tell(conn, now, SeatContacts::of(snapshot, seat, epoch));
            }
        }
    }
}

fn tell(conn: &mut Connection, now: NetTime, contacts: SeatContacts) {
    if conn.has_other_contacts(&contacts)
        && let Some(message) = conn.bytes_of(&Message::SeatContacts(contacts.clone()))
    {
        send_control(conn, Some(now), message);
        conn.contacts = Some(contacts);
    }
}
