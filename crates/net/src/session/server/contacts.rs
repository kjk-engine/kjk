//! The host tells each player what the sensors of that player's craft have found
//! (`session::contacts`).

use sim::{CellId, Snapshot};

use super::{Connection, Server, send_control};
use crate::NetTime;
use crate::session::contacts::{EVERY, SeatContacts};
use crate::session::msg::Message;

impl Connection {
    /// Whether the player knows something else than `now` in `cell`. A client that has not been
    /// told of a craft knows no contacts and no craft.
    fn has_other_contacts(&self, cell: Option<CellId>, now: &SeatContacts) -> bool {
        match &self.contacts {
            Some((told_cell, told)) if *told_cell == cell && told.epoch == now.epoch => told != now,
            Some((_, told)) => now.craft.is_some() || told.craft.is_some(),
            None => now.craft.is_some(),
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
                tell(conn, now, None, contacts);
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
            let home = conn.switched_cells().and_then(|cells| {
                let cell = cells.views().first()?.cell;
                let (epoch, snapshot) = host.home_of(cells)?;
                Some((cell, epoch, snapshot))
            });
            if let Some((cell, epoch, snapshot)) = home {
                tell(
                    conn,
                    now,
                    Some(cell),
                    SeatContacts::of(snapshot, seat, epoch),
                );
            }
        }
    }
}

fn tell(conn: &mut Connection, now: NetTime, cell: Option<CellId>, contacts: SeatContacts) {
    if conn.has_other_contacts(cell, &contacts) {
        if let Some(message) = conn.bytes_of(&Message::SeatContacts(contacts.clone())) {
            send_control(conn, Some(now), message);
            conn.contacts = Some((cell, contacts));
        }
    } else if contacts.craft.is_none()
        && conn
            .contacts
            .as_ref()
            .is_some_and(|(told_cell, told)| *told_cell != cell || told.epoch != contacts.epoch)
    {
        conn.contacts = Some((cell, contacts));
    }
}

#[cfg(feature = "probes")]
pub mod probes {
    use sim::contacts::ContactLevel;
    use sim::{Level, SimId, TickRate};

    use super::*;
    use crate::Peer;
    use crate::handshake::Credentials;
    use crate::link;
    use crate::session::msg::LevelRequest;
    use crate::session::server::ServerConfig;
    use crate::wire::{ClientModsSummary, PeerTarget};

    fn test_credentials(name: &str) -> Credentials {
        Credentials {
            build: "test".to_string(),
            rules_edition: 0,
            combat_modes: Vec::new(),
            sync_capable: false,
            games: Vec::new(),
            name: name.to_string(),
            reconnect: None,
            client_mods: ClientModsSummary::default(),
            target: PeerTarget::default(),
        }
    }

    fn connected_server() -> Server {
        let config = ServerConfig {
            seats: 2,
            rate: TickRate::default(),
            every: 2,
            link: link::Config::default(),
            load_wait_us: 1_000_000,
            secret: [9; 32],
            join_key: None,
            credentials: test_credentials("host"),
            stances: Vec::new(),
            collision: 1,
            quorum_percent: 100,
        };
        let mut server = Server::new(config, LevelRequest::Stage(Level::arena().id()));
        server.open(NetTime(0), Peer::Local(1), 7, &test_credentials("pilot"));
        server
    }

    pub fn cell_switch_same_epoch_and_disembark_invalidate_contacts_cache() {
        let mut server = connected_server();
        let conn = &mut server.connections[0].as_mut().expect("connected").conn;
        let sent = |conn: &Connection| conn.link.reliable_in_flight();
        let base = sent(conn);

        // Boarding in Cell(0) sends contacts.
        let in_craft = SeatContacts {
            epoch: 2,
            craft: Some(SimId(10)),
            found: vec![(SimId(20), ContactLevel::Detected)],
        };
        tell(conn, NetTime(1), Some(CellId(0)), in_craft.clone());
        assert_eq!(sent(conn), base + 1);
        assert_eq!(conn.contacts, Some((Some(CellId(0)), in_craft.clone())));

        // Identical contacts in the same cell and epoch are suppressed.
        tell(conn, NetTime(2), Some(CellId(0)), in_craft.clone());
        assert_eq!(sent(conn), base + 1);

        // Crossing into Cell(1) at the SAME epoch with identical craft & contacts must still send.
        tell(conn, NetTime(3), Some(CellId(1)), in_craft.clone());
        assert_eq!(sent(conn), base + 2);
        assert_eq!(conn.contacts, Some((Some(CellId(1)), in_craft.clone())));

        // Disembarking across a cell/epoch change must send an empty update and clear stale state.
        let on_foot_c2 = SeatContacts {
            epoch: 3,
            craft: None,
            found: Vec::new(),
        };
        tell(conn, NetTime(4), Some(CellId(2)), on_foot_c2.clone());
        assert_eq!(sent(conn), base + 3);
        assert_eq!(conn.contacts, Some((Some(CellId(2)), on_foot_c2.clone())));

        // Staying on foot in Cell(2) does not resend.
        tell(conn, NetTime(5), Some(CellId(2)), on_foot_c2);
        assert_eq!(sent(conn), base + 3);

        // Moving on foot back to Cell(0) at epoch 2 does not send, and updates cached cell/epoch.
        let on_foot_c0 = SeatContacts {
            epoch: 2,
            craft: None,
            found: Vec::new(),
        };
        tell(conn, NetTime(6), Some(CellId(0)), on_foot_c0.clone());
        assert_eq!(sent(conn), base + 3);
        assert_eq!(conn.contacts, Some((Some(CellId(0)), on_foot_c0)));

        // Re-boarding the same craft in Cell(0) at epoch 2 sends contacts again.
        tell(conn, NetTime(7), Some(CellId(0)), in_craft.clone());
        assert_eq!(sent(conn), base + 4);
        assert_eq!(conn.contacts, Some((Some(CellId(0)), in_craft)));
    }
}
