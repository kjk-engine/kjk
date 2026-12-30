//! The crafts at the ports of a station that lead into an area.
//!
//! A port of a station can lead straight into an area of the game. A craft without an inside, such
//! as an escape pod, lets its crew out there. The area is a cell of its own, so its snapshots have
//! neither the craft nor its seats. The host therefore tells each player in the area which crafts
//! are at its ports, where they are and which seat is free. The key for seats and its line on the
//! screen need nothing else.
//!
//! The players in the rooms of the station see the same craft at a port of their rooms, although
//! nobody gets into it from there. They are told only its number, so that the key leaves it out.
//!
//! A player who is not told anything knows no such craft. So a game without such ports has no
//! bytes of this message.
//!
//! ```text
//! ports     = count varint, (craft varint, seat u8, then only if seat is not 0:
//!             class u64, port u64)*
//!             the numbers of the crafts rise
//!             seat   0: nobody gets in from here, otherwise the first free seat + 1
//!             class  the record of the craft
//!             port   the record of the port, which names a door of the area
//! ```

use sim::{CraftAtPort, InternId, PortEntry, SimId};

use crate::wire::{Reader, WireError, put_u64, put_varint};

/// The host looks for changes every so many ticks. That is five times a second.
pub const EVERY: u64 = 25;

/// The most crafts that a player is told. No station has so many ports.
pub const MOST: usize = 64;

pub(super) fn put(crafts: &[CraftAtPort], out: &mut Vec<u8>) {
    let crafts = &crafts[..crafts.len().min(MOST)];
    put_varint(out, crafts.len() as u64);
    for at in crafts {
        put_varint(out, u64::from(at.craft.0));
        // A vehicle never has 255 seats.
        let seat = at.entry.and_then(|entry| entry.seat.checked_add(1));
        out.push(seat.unwrap_or(0));
        if let Some(entry) = at.entry.filter(|_| seat.is_some()) {
            put_u64(out, entry.class.0);
            put_u64(out, entry.port.0);
        }
    }
}

pub(super) fn read(input: &mut Reader<'_>) -> Result<Vec<CraftAtPort>, WireError> {
    let count = input.count("crafts at ports", MOST)?;
    let mut crafts: Vec<CraftAtPort> = Vec::with_capacity(count);
    for _ in 0..count {
        let craft = SimId(input.varint32("craft at a port")?);
        if crafts.last().is_some_and(|last| last.craft >= craft) {
            return Err(WireError::Invalid {
                what: "order of crafts at ports",
            });
        }
        let seat = input.u8("seat of a craft at a port")?.checked_sub(1);
        let entry = match seat {
            Some(seat) => Some(PortEntry {
                class: InternId(input.u64("record of a craft at a port")?),
                port: InternId(input.u64("record of a port")?),
                seat,
            }),
            None => None,
        };
        crafts.push(CraftAtPort { craft, entry });
    }
    Ok(crafts)
}
