//! Where the cell of a player's character is in the galaxy.
//!
//! The snapshot of a cell says nothing of the star system around it. Only the universe on the
//! host knows that. The host therefore tells each player with the cell form where the cell of
//! the own character is, and what the time of the galaxy is there. The game paints the sky of
//! open space from it.
//!
//! ```text
//! place     = spot u8 (0 none, 1 in a system, 2 between the stars),
//!             in a system: system u64, then three zigzag varints in millimetres
//!             between the stars: three zigzag varints in kilometres
//!             rotation of the cell: four zigzag varints
//!             time of the galaxy varint, in milliseconds
//! ```

use sim::{DetQuat, InGalaxy, InternId};
use space_api::Spot;

use crate::wire::{Reader, WireError, put_u64, put_varint, zigzag};

/// The host looks for changes every so many ticks. That is five times a second.
pub const EVERY: u64 = 25;

/// A place in a system is told again when it moved so far, in millimetres. That is 1,000 km.
const MOVED_MM: u64 = 1_000_000_000;

/// A place is told again after so many milliseconds of the galaxy's time, because the planets
/// move.
const AGED_MS: u64 = 60_000;

/// Whether a player who was told `told` has to be told `now`.
pub fn is_news(told: &InGalaxy, now: &InGalaxy) -> bool {
    let moved = match (told.spot, now.spot) {
        (
            Some(Spot::In { system, at_mm }),
            Some(Spot::In {
                system: other,
                at_mm: at,
            }),
        ) => system != other || (at_mm.iter().zip(&at)).any(|(a, b)| a.abs_diff(*b) >= MOVED_MM),
        (one, other) => one != other,
    };
    moved || told.rot != now.rot || told.galaxy_ms.abs_diff(now.galaxy_ms) >= AGED_MS
}

pub(super) fn put(place: &InGalaxy, out: &mut Vec<u8>) {
    let axes = |out: &mut Vec<u8>, at: [i64; 3]| {
        at.into_iter()
            .for_each(|axis| put_varint(out, zigzag(axis)));
    };
    match place.spot {
        None => out.push(0),
        Some(Spot::In { system, at_mm }) => {
            out.push(1);
            put_u64(out, system.0);
            axes(out, at_mm);
        }
        Some(Spot::Between(at_km)) => {
            out.push(2);
            axes(out, at_km);
        }
    }
    for part in place.rot.raw() {
        put_varint(out, zigzag(i64::from(part)));
    }
    put_varint(out, place.galaxy_ms);
}

pub(super) fn read(input: &mut Reader<'_>) -> Result<InGalaxy, WireError> {
    let what = "place in the galaxy";
    let axes = |input: &mut Reader<'_>| -> Result<[i64; 3], WireError> {
        Ok([
            input.zigzag(what)?,
            input.zigzag(what)?,
            input.zigzag(what)?,
        ])
    };
    let spot = match input.u8(what)? {
        0 => None,
        1 => Some(Spot::In {
            system: InternId(input.u64(what)?),
            at_mm: axes(input)?,
        }),
        2 => Some(Spot::Between(axes(input)?)),
        got => return Err(WireError::Kind { what, got }),
    };
    let mut raw = [0; 4];
    for part in &mut raw {
        *part = i32::try_from(input.zigzag(what)?).map_err(|_| WireError::Invalid { what })?;
    }
    Ok(InGalaxy {
        spot,
        rot: DetQuat::from_raw(raw).ok_or(WireError::Invalid { what })?,
        galaxy_ms: input.varint(what)?,
    })
}

#[cfg(feature = "probes")]
pub mod probes {
    use super::*;

    fn place(spot: Option<Spot>, galaxy_ms: u64) -> InGalaxy {
        InGalaxy {
            spot,
            rot: DetQuat::nearest([-0.24, 0.0, 0.0, 0.97]),
            galaxy_ms,
        }
    }

    /// Every kind of place comes back as it was sent, and damaged bytes are refused.
    pub fn places_come_back() {
        let far = [i64::MIN, 0, i64::MAX];
        let system = InternId::of("kjk.space:system/test");
        for spot in [
            None,
            Some(Spot::In { system, at_mm: far }),
            Some(Spot::Between(far)),
        ] {
            let sent = place(spot, u64::MAX);
            let mut bytes = Vec::new();
            put(&sent, &mut bytes);
            let mut input = Reader::new(&bytes);
            assert_eq!(read(&mut input), Ok(sent));
            assert!(input.rest().is_empty());
            for len in 0..bytes.len() {
                assert!(read(&mut Reader::new(&bytes[..len])).is_err());
            }
        }
        assert!(read(&mut Reader::new(&[3, 0, 0, 0, 0, 0])).is_err());
        // A rotation of nothing is no rotation.
        assert!(read(&mut Reader::new(&[0, 0, 0, 0, 0, 0])).is_err());
    }

    /// A small step is not told, and a large one, another system and a later time are.
    pub fn small_steps_are_no_news() {
        let system = InternId(1);
        let at = |x: i64| {
            Some(Spot::In {
                system,
                at_mm: [x, 0, 0],
            })
        };
        let told = place(at(0), 0);
        assert!(!is_news(&told, &told));
        assert!(!is_news(&told, &place(at(999_999_999), 59_999)));
        assert!(is_news(&told, &place(at(-1_000_000_000), 0)));
        assert!(is_news(&told, &place(at(0), 60_000)));
        assert!(is_news(&told, &place(None, 0)));
        assert!(is_news(&told, &place(Some(Spot::Between([0; 3])), 0)));
        let other = Some(Spot::In {
            system: InternId(2),
            at_mm: [0; 3],
        });
        assert!(is_news(&told, &place(other, 0)));
    }
}
