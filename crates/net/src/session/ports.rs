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
//! A player in a seat of such a craft looks through its port into the area, or into the rooms of a
//! ship. The players in the cell with the craft are told where the port leads.
//!
//! A player who is not told anything knows no such craft. So a game without such ports has no
//! bytes of this message.
//!
//! ```text
//! ports     = count varint, (craft varint, way u8, then
//!             for a way from 1 to 254: class u64, port u64
//!             for the way 255: hatch)*
//!             the numbers of the crafts rise
//!             way    0: nobody gets in from here, 255: a player in the craft looks out,
//!                    otherwise the first free seat + 1
//!             class  the record of the craft
//!             port   the record of the port, which names a door of the area
//!             hatch  a portal as in message 27. Its first side is seen from the craft.
//! ```

use sim::{CraftAtPort, InternId, Joint, PortEntry, Portal, SimId};

use crate::wire::{Reader, WireError, put_u64, put_varint};

/// The host looks for changes every so many ticks. That is five times a second.
pub const EVERY: u64 = 25;

/// The most crafts that a player is told. No station has so many ports.
pub const MOST: usize = 64;

/// The way of a craft whose port leads somewhere for the player in it.
const HATCH: u8 = u8::MAX;

pub(super) fn put(crafts: &[CraftAtPort], out: &mut Vec<u8>) {
    let crafts = &crafts[..crafts.len().min(MOST)];
    put_varint(out, crafts.len() as u64);
    for at in crafts {
        put_varint(out, u64::from(at.craft.0));
        // A vehicle never has 254 seats.
        let entry = at.entry.filter(|entry| entry.seat < HATCH - 1);
        match (entry, &at.hatch) {
            (Some(entry), _) => {
                out.push(entry.seat + 1);
                put_u64(out, entry.class.0);
                put_u64(out, entry.port.0);
            }
            (None, Some(hatch)) => {
                out.push(HATCH);
                out.extend_from_slice(&sim::portals_bytes(std::slice::from_ref(hatch)));
            }
            (None, None) => out.push(0),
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
        let (mut entry, mut hatch) = (None, None);
        match input.u8("way of a craft at a port")? {
            0 => {}
            HATCH => hatch = Some(read_hatch(input)?),
            next => {
                entry = Some(PortEntry {
                    class: InternId(input.u64("record of a craft at a port")?),
                    port: InternId(input.u64("record of a port")?),
                    seat: next - 1,
                });
            }
        }
        crafts.push(CraftAtPort {
            craft,
            entry,
            hatch,
        });
    }
    Ok(crafts)
}

fn read_hatch(input: &mut Reader<'_>) -> Result<Portal, WireError> {
    let wrong = WireError::Invalid {
        what: "port of a craft",
    };
    let Ok((mut portals, len)) = sim::read_portals(input.clone().rest(), 1) else {
        return Err(wrong);
    };
    input.take(len, "port of a craft")?;
    // Only such a portal says itself how its two sides lie to each other.
    portals
        .pop()
        .filter(|hatch| hatch.joint == Joint::Opening)
        .ok_or(wrong)
}
