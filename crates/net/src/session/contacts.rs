//! What the sensors of a player's craft have found.
//!
//! Only the host knows the contacts of a craft (`sim::contacts`). No snapshot for a client
//! contains them. The host therefore tells each player who joined the contacts of the craft in
//! which that player's character sits, and no others. The player's HUD and the drawing modules of
//! mods show them.
//!
//! ```text
//! contacts  = epoch u16, in a craft u8 (0 or 1), then only in a craft:
//!             craft varint, count varint, (craft varint, level u8)*
//!             the numbers of the crafts rise
//! ```

use sim::contacts::{ContactLevel, MAX_CONTACTS};
use sim::{Seat, SimId, Snapshot};

use crate::wire::{Reader, WireError, put_u16, put_varint};

/// The host looks for changes every so many ticks. That is five times a second.
pub const EVERY: u64 = 25;

/// What the sensors of a player's craft have found.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SeatContacts {
    /// The epoch of the level or of the cell that the numbers belong to.
    pub epoch: u16,
    /// The craft in which the player's character sits. `None` for a character on foot.
    pub craft: Option<SimId>,
    /// The crafts that its sensors found, by rising number, and how much they know of each.
    pub found: Vec<(SimId, ContactLevel)>,
}

impl SeatContacts {
    /// The contacts that the player in `seat` may know, in a snapshot of the host.
    pub fn of(snapshot: &Snapshot, seat: Seat, epoch: u16) -> SeatContacts {
        let craft = (!snapshot.crafts.is_empty())
            .then(|| snapshot.body(seat))
            .flatten()
            .and_then(|own| {
                let sits = |seats: &sim::craft::Seats| seats.of(own.id).is_some();
                (snapshot.crafts.iter()).find(|(_, craft)| craft.seats.as_ref().is_some_and(sits))
            })
            .map(|(id, _)| *id);
        let found = craft.map_or(&[][..], |craft| snapshot.contacts.of(craft));
        SeatContacts {
            epoch,
            craft,
            found: (found.iter())
                .map(|contact| (contact.craft, contact.level))
                .collect(),
        }
    }

    pub(super) fn put(&self, out: &mut Vec<u8>) {
        put_u16(out, self.epoch);
        out.push(u8::from(self.craft.is_some()));
        let Some(craft) = self.craft else {
            return;
        };
        put_varint(out, u64::from(craft.0));
        let found = &self.found[..self.found.len().min(MAX_CONTACTS)];
        put_varint(out, found.len() as u64);
        for (id, level) in found {
            put_varint(out, u64::from(id.0));
            out.push(*level as u8);
        }
    }

    pub(super) fn read(input: &mut Reader<'_>) -> Result<SeatContacts, WireError> {
        let epoch = input.u16("epoch")?;
        let mut contacts = SeatContacts {
            epoch,
            ..SeatContacts::default()
        };
        if !input.flag("in a craft")? {
            return Ok(contacts);
        }
        contacts.craft = Some(SimId(input.varint32("craft")?));
        let count = input.count("contacts", MAX_CONTACTS)?;
        for _ in 0..count {
            let id = SimId(input.varint32("contact")?);
            if contacts.found.last().is_some_and(|(last, _)| *last >= id) {
                return Err(WireError::Invalid {
                    what: "order of contacts",
                });
            }
            let level = match input.u8("level of a contact")? {
                0 => ContactLevel::Detected,
                1 => ContactLevel::Identified,
                2 => ContactLevel::Scanned,
                got => {
                    return Err(WireError::Kind {
                        what: "level of a contact",
                        got,
                    });
                }
            };
            contacts.found.push((id, level));
        }
        Ok(contacts)
    }
}
