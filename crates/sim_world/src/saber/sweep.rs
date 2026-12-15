//! Active saber sweep data types stored on `Fighter`.
//! Real-time sweep accumulation and delivery logic live in `combat_action::sabers::sweep`.

use sim_core::SimId;
use sim_core::wire::{ByteReader, DecodeError, Writer};

use super::Move;
use crate::math::Vec3;
use crate::{read_fixed, write_fixed};

/// Most bodies one attack keeps count of.
pub const CONTACTS: usize = 4;

/// A body an attack is cutting, or has cut.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Contact {
    pub victim: SimId,
    pub pending: f32,
    pub delivered: u16,
    pub touched_ms: u64,
    /// When the current pending sweep through it began (sim ms).
    pub started_ms: u64,
    /// When the last hit was delivered to it in this move (sim ms; 0 before any).
    pub delivered_ms: u64,
    pub point: Vec3,
    pub direction: Vec3,
    pub turned: bool,
    pub drawn: bool,
}

/// Roll budget parameters for a swing (thousandths of a roll).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pay {
    pub pass: u16,
    pub budget: u16,
    pub several: bool,
}

impl Pay {
    /// A single swing's budget: one roll, all of it at once.
    pub const ONE: Pay = Pay {
        pass: 1000,
        budget: 1000,
        several: false,
    };
}

/// The attack under way and its recorded contacts.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Swing {
    pub saber_move: Move,
    pub flip: bool,
    pub cadence_ms: u32,
    pub struck_ms: u64,
    pub contacts: [Option<Contact>; CONTACTS],
}

impl Swing {
    pub fn encode(&self, out: &mut Writer) {
        out.u8(self.saber_move as u8);
        out.u8(u8::from(self.flip));
        out.u32(self.cadence_ms);
        out.u64(self.struck_ms);
        for contact in &self.contacts {
            write_fixed(out, contact.as_ref(), &BLANK_CONTACT, |c, out| {
                out.u32(c.victim.0);
                out.f32(c.pending);
                out.u16(c.delivered);
                out.u64(c.touched_ms);
                out.u64(c.started_ms);
                out.u64(c.delivered_ms);
                for value in c.point.iter().chain(&c.direction) {
                    out.f32(*value);
                }
                out.u8(u8::from(c.turned));
                out.u8(u8::from(c.drawn));
            });
        }
    }

    pub fn decode(input: &mut ByteReader<'_>) -> Result<Swing, DecodeError> {
        Self::decode_versioned(input, true)
    }

    pub fn decode_versioned(
        input: &mut ByteReader<'_>,
        has_pass_times: bool,
    ) -> Result<Swing, DecodeError> {
        let at = input.at();
        let saber_move =
            Move::from_index(u16::from(input.u8()?)).ok_or(input.invalid("swing move", at))?;
        let at = input.at();
        let flip = match input.u8()? {
            0 => false,
            1 => true,
            _ => return Err(input.invalid("swing flip", at)),
        };
        let cadence_ms = input.u32()?;
        let struck_ms = input.u64()?;
        fn decode_contact_with(
            input: &mut ByteReader<'_>,
            has_pass_times: bool,
        ) -> Result<Contact, DecodeError> {
            let victim = SimId(input.u32()?);
            let pending = input.f32()?;
            let delivered = input.u16()?;
            let touched_ms = input.u64()?;
            let (started_ms, delivered_ms) = if has_pass_times {
                (input.u64()?, input.u64()?)
            } else {
                (touched_ms, 0)
            };
            let mut values = [0.0f32; 6];
            for value in &mut values {
                *value = input.f32()?;
            }
            let turned = input.u8()? != 0;
            let drawn = input.u8()? != 0;
            Ok(Contact {
                victim,
                pending,
                delivered,
                touched_ms,
                started_ms,
                delivered_ms,
                point: [values[0], values[1], values[2]],
                direction: [values[3], values[4], values[5]],
                turned,
                drawn,
            })
        }
        let decode_contact: fn(&mut ByteReader<'_>) -> Result<Contact, DecodeError> =
            if has_pass_times {
                |input| decode_contact_with(input, true)
            } else {
                |input| decode_contact_with(input, false)
            };
        let mut contacts = [None; CONTACTS];
        for slot in &mut contacts {
            *slot = read_fixed(input, &BLANK_CONTACT, decode_contact, "contact flag")?;
        }
        Ok(Swing {
            saber_move,
            flip,
            cadence_ms,
            struck_ms,
            contacts,
        })
    }
}

const BLANK_CONTACT: Contact = Contact {
    victim: SimId(0),
    pending: 0.0,
    delivered: 0,
    touched_ms: 0,
    started_ms: 0,
    delivered_ms: 0,
    point: [0.0; 3],
    direction: [0.0; 3],
    turned: false,
    drawn: false,
};

/// A delivery: `victim` takes `share` thousandths of a roll.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Delivery {
    pub victim: SimId,
    pub share: u16,
    pub point: Vec3,
    pub direction: Vec3,
    pub cadence_ms: u32,
}
