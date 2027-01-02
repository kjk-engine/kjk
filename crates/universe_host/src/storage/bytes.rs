//! The bytes of a commit.

use std::sync::Arc;

use net::session::SeatKey;
use sim::{DecodeError, RowKey, Seat, SimId};
use sim_core::wire::{ByteReader, Writer};

use super::{Commit, Gone, Guest, Reason};

const MAGIC: &[u8; 4] = b"KJKD";
const FORMAT: u32 = 3;
/// The hash of everything before it is at the end.
const HASH: usize = 32;

impl Commit {
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Writer::default();
        out.bytes(MAGIC);
        out.u32(FORMAT);
        out.u16(self.universe);
        out.u64(self.number);
        out.u64(self.term);
        out.u64(self.tick);
        out.u64(self.time_ms);
        out.u32(self.reasons.len() as u32);
        for reason in &self.reasons {
            out.u64(reason.tick);
            out.string(&reason.what);
            out.u32(reason.who.len() as u32);
            for id in &reason.who {
                out.u32(id.0);
            }
            match reason.seat {
                None => out.u8(0),
                Some(Seat(seat)) => {
                    out.u8(1);
                    out.u8(seat);
                }
            }
        }
        out.u32(self.guests.len() as u32);
        for guest in &self.guests {
            out.u8(guest.seat.0);
            out.bytes(&guest.key.0);
        }
        out.u32(self.gone.len() as u32);
        for gone in &self.gone {
            out.u8(gone.seat.0);
            out.bytes(&gone.key.0);
            out.u16(gone.to);
        }
        out.u8(u8::from(self.is_whole));
        out.u32(self.changes.len() as u32);
        for (key, value) in &self.changes {
            key.encode(&mut out);
            match value {
                None => out.u8(0),
                Some(value) => {
                    out.u8(1);
                    out.section(value);
                }
            }
        }
        let hash = blake3::hash(&out.0);
        out.bytes(hash.as_bytes());
        out.0
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Self, DecodeError> {
        let format = "commit of a universe";
        let damaged = |what| ByteReader::new(format, bytes).invalid(what, 0);
        let (body, hash) = (bytes.len().checked_sub(HASH))
            .map(|end| bytes.split_at(end))
            .ok_or_else(|| damaged("length"))?;
        if blake3::hash(body).as_bytes() != hash {
            return Err(damaged("hash"));
        }
        let mut input = ByteReader::new(format, body);
        if input.take(MAGIC.len())? != MAGIC || input.u32()? != FORMAT {
            return Err(damaged("format"));
        }
        let (universe, number, term) = (input.u16()?, input.u64()?, input.u64()?);
        let (tick, time_ms) = (input.u64()?, input.u64()?);
        let mut reasons = Vec::new();
        for _ in 0..input.u32()? {
            reasons.push(Reason {
                tick: input.u64()?,
                what: input.string()?,
                who: (0..input.u32()?)
                    .map(|_| Ok(SimId(input.u32()?)))
                    .collect::<Result<_, DecodeError>>()?,
                seat: match input.u8()? {
                    0 => None,
                    _ => Some(Seat(input.u8()?)),
                },
            });
        }
        let mut guests = Vec::new();
        for _ in 0..input.u32()? {
            guests.push(Guest {
                seat: Seat(input.u8()?),
                key: SeatKey(input.array()?),
            });
        }
        let mut gone = Vec::new();
        for _ in 0..input.u32()? {
            gone.push(Gone {
                seat: Seat(input.u8()?),
                key: SeatKey(input.array()?),
                to: input.u16()?,
            });
        }
        let is_whole = input.u8()? != 0;
        let mut changes = Vec::new();
        for _ in 0..input.u32()? {
            let key = RowKey::decode(&mut input)?;
            let value = match input.u8()? {
                0 => None,
                _ => Some(Arc::from(input.section()?)),
            };
            changes.push((key, value));
        }
        input.finish()?;
        Ok(Self {
            universe,
            number,
            term,
            tick,
            time_ms,
            reasons,
            guests,
            gone,
            is_whole,
            changes,
        })
    }
}
